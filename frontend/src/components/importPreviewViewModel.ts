import type {
  ConvictionClosePosition,
  ImportAssetGroup,
  ImportPreview,
  ImportRefreshKind,
  ImportRefreshPreview,
  ImportResult,
  ImportRowNote,
  ImportSource,
} from "../api/types";
import type { State } from "./ImportView";
import { formatGroupedNumber } from "./valuationDisplay";

export type ConvictionChoice = "keep" | "other";

export function selectedFromPreview(
  preview: ImportPreview,
  source: ImportSource,
): Record<string, boolean> {
  if (source === "sharesight") {
    return Object.fromEntries(
      preview.assets.map((asset) => [asset.asset_key, asset.default_selected]),
    );
  }

  const ignoredKeys = preview.ignored.flatMap((entry) => entry.asset_keys);
  const excluded = new Set([...preview.excluded, ...ignoredKeys]);
  const selected = Object.fromEntries(
    preview.assets.map((asset) => [
      asset.asset_key,
      !excluded.has(asset.asset_key),
    ]),
  );
  // Ignored securities can be excluded without a row in the asset table.
  for (const key of excluded) {
    selected[key] = false;
  }
  return selected;
}

export function isAssetSelected(
  asset: ImportAssetGroup,
  selected: Record<string, boolean>,
): boolean {
  return selected[asset.asset_key] !== false;
}

export function selectionExclusions(
  selected: Record<string, boolean>,
): string[] {
  return Object.keys(selected).filter((key) => selected[key] === false);
}

export function excludeForRequest(
  _preview: ImportPreview,
  selected: Record<string, boolean>,
): string[] {
  return selectionExclusions(selected);
}

export interface IgnoredLine {
  count: number;
  entries: {
    isin: string;
    name: string;
    ignoredOn: string;
    flags: { label: string; tone: "warning" | "muted" }[];
  }[];
}

export function ignoredLine(preview: ImportPreview): IgnoredLine {
  const entries = preview.ignored.map((entry) => {
    const flags: IgnoredLine["entries"][number]["flags"] = [];
    if (entry.rows_after_ignored > 0) {
      const count = formatGroupedNumber(entry.rows_after_ignored);
      const rows = entry.rows_after_ignored === 1 ? "row" : "rows";
      flags.push({
        label: `${count} ${rows} dated after you ignored it`,
        tone: "warning",
      });
    }
    if (entry.has_ledger_rows) {
      flags.push({ label: "has ledger rows", tone: "warning" });
    }
    if (entry.asset_keys.length === 0) {
      flags.push({ label: "not in this export", tone: "muted" });
    }
    return {
      isin: entry.isin,
      name: entry.name,
      ignoredOn: entry.ignored_on,
      flags,
    };
  });
  return { count: entries.length, entries };
}

export function canMarkIgnored(asset: ImportAssetGroup): boolean {
  return asset.can_ignore;
}

export function previewMatchesSelection(
  preview: ImportPreview,
  selected: Record<string, boolean>,
): boolean {
  const excluded = excludeForRequest(preview, selected);
  return (
    excluded.length === preview.excluded.length &&
    preview.excluded.every((key) => selected[key] === false)
  );
}

function previewNeedsUpdate(state: State): boolean {
  return (
    state.previewStatus !== "current" ||
    state.preview?.mode !== state.mode ||
    (state.source === "avanza" &&
      state.preview !== null &&
      !previewMatchesSelection(state.preview, state.selected))
  );
}

export function shouldRepreview(state: State): boolean {
  return (
    state.source === "avanza" &&
    state.preview !== null &&
    state.pending === null &&
    state.previewStatus !== "failed" &&
    state.phase !== "committing" &&
    previewNeedsUpdate(state)
  );
}

export function allSelectableSelected(
  preview: ImportPreview,
  selected: Record<string, boolean>,
): boolean {
  const selectable = preview.assets.filter((asset) => !asset.skipped_reason);
  return (
    selectable.length > 0 &&
    selectable.every((asset) => isAssetSelected(asset, selected))
  );
}

function noteFingerprint(note: ImportRowNote): string {
  return `${note.row ?? "none"}:${note.code}:${note.message}`;
}

function hasBlockingErrors(
  preview: ImportPreview,
  selected: Record<string, boolean>,
): boolean {
  const selectedHasErrors = preview.assets.some(
    (asset) => isAssetSelected(asset, selected) && asset.errors.length > 0,
  );
  const assetErrorKeys = new Set(
    preview.assets.flatMap((asset) => asset.errors.map(noteFingerprint)),
  );
  const hasGlobalErrors = preview.errors.some(
    (note) => !assetErrorKeys.has(noteFingerprint(note)),
  );
  return selectedHasErrors || hasGlobalErrors;
}

export function activeConvictionClosePositions(
  preview: ImportPreview | null,
  selected: Record<string, boolean>,
): ConvictionClosePosition[] {
  return (
    preview?.conviction_close_positions.filter(
      (position) => selected[position.asset_key] !== false,
    ) ?? []
  );
}

export function allConvictionChoicesMade(
  positions: ConvictionClosePosition[],
  choices: Record<string, ConvictionChoice>,
): boolean {
  return positions.every(
    (position) => choices[position.asset_key] !== undefined,
  );
}

export function convictionCommitParams(
  positions: ConvictionClosePosition[],
  choices: Record<string, ConvictionChoice>,
): { keep: string[]; toOther: string[] } {
  const keep: string[] = [];
  const toOther: string[] = [];
  for (const position of positions) {
    const choice = choices[position.asset_key];
    if (choice === "keep") {
      keep.push(position.asset_key);
    } else if (choice === "other") {
      toOther.push(position.asset_key);
    }
  }
  return { keep, toOther };
}

export function requiresRemovalTick(preview: ImportPreview | null): boolean {
  return preview?.refresh?.requires_removal_tick === true;
}

export function changeConfirmation(
  preview: ImportPreview,
  removalConfirmed: boolean,
): string | undefined {
  if (requiresRemovalTick(preview) && !removalConfirmed) {
    return undefined;
  }
  return preview.refresh?.change_token ?? undefined;
}

export function avanzaCommitBlockedReason(state: State): string | null {
  if (state.pending) {
    return "Wait for the ignore change to finish.";
  }
  const assets = state.preview?.assets;
  const hasWritableAssets = assets?.some(
    (asset) =>
      asset.has_proposed_change && isAssetSelected(asset, state.selected),
  );
  if (hasWritableAssets) {
    return null;
  }
  if (state.mode === "append") {
    return "Nothing to import for the selected securities.";
  }
  return assets?.some((asset) => asset.has_proposed_change)
    ? "Nothing to update for the selected securities."
    : "Nothing to update: the ledger already matches this export.";
}

export function commitBlockedReason(
  state: State,
  previewLoading = false,
): string | null {
  const { preview } = state;
  if (
    !preview ||
    previewLoading ||
    state.phase === "previewing" ||
    previewNeedsUpdate(state)
  ) {
    return "The preview needs to be updated.";
  }
  if (preview.refresh?.refusal) {
    return preview.refresh.refusal.message;
  }
  if (requiresRemovalTick(preview) && !state.removalConfirmed) {
    return "Confirm the removals to update this import.";
  }
  if (hasBlockingErrors(preview, state.selected)) {
    return "Resolve the import errors before committing.";
  }
  const activePositions = activeConvictionClosePositions(
    preview,
    state.selected,
  );
  if (!allConvictionChoicesMade(activePositions, state.convictionChoices)) {
    return "Choose what to do with each closing position's conviction.";
  }
  if (state.source === "avanza") {
    return avanzaCommitBlockedReason(state);
  }
  if (
    state.mode === "append" &&
    preview.already_imported_assets.length > 0 &&
    preview.assets.length === 0
  ) {
    return "All rows are already imported — nothing to commit";
  }
  return null;
}

export function commitReasonDisplay(
  blockedReason: string | null,
  {
    previewLoading,
    repreview,
    refusal,
    reasonId,
    refusalId,
  }: {
    previewLoading: boolean;
    repreview: boolean;
    refusal: string | undefined;
    reasonId: string;
    refusalId: string;
  },
) {
  if (refusal) {
    return { visibleReason: null, describedById: refusalId, title: undefined };
  }
  if (previewLoading || repreview || blockedReason === null) {
    return {
      visibleReason: null,
      describedById: undefined,
      title: blockedReason ?? undefined,
    };
  }
  return {
    visibleReason: blockedReason,
    describedById: reasonId,
    title: undefined,
  };
}

export function canChooseAppend(state: State): boolean {
  return (
    state.source === "avanza" &&
    state.mode === "refresh" &&
    state.preview?.replace_candidate_batch_id != null
  );
}

export function refreshResultSummary({ mode, result }: State): string | null {
  if (mode !== "refresh" || !result) {
    return null;
  }

  return [
    `Removed ${formatGroupedNumber(result.removed)}`,
    `Re-dated ${formatGroupedNumber(result.redated)}`,
    `Filled ${formatGroupedNumber(result.filled)}`,
  ].join(" · ");
}

export function showUndo(result: ImportResult): boolean {
  return result.rollback_available;
}

const kindNames: Record<ImportRefreshKind, string> = {
  BUY: "buy",
  SELL: "sell",
  SPLIT: "split",
  DIVIDEND: "dividend",
};

const refreshDetailCodes = new Set([
  "will_be_removed",
  "redated_by_avanza",
  "updated_by_avanza",
  "possibly_redated",
  "likely_earlier_redate_twin",
  "dividend_restated_by_avanza",
]);

export function previewWarnings(preview: ImportPreview): ImportRowNote[] {
  return preview.refresh
    ? preview.warnings.filter((note) => !refreshDetailCodes.has(note.code))
    : preview.warnings;
}

export function previewScope(preview: ImportPreview) {
  const period = preview.covered_period;
  return {
    coveredPeriod: period ? `${period.from} – ${period.to}` : null,
    accounts: preview.accounts.join(", "),
  };
}

interface RemovalGroup {
  name: string;
  rows: { key: string; trade: string; date: string; labels: string[] }[];
}

export function refreshSummary(refresh: ImportRefreshPreview) {
  const removalGroups = new Map<string, RemovalGroup>();
  const trade = (kind: ImportRefreshKind, quantity: number) =>
    `${kindNames[kind]} ${formatGroupedNumber(quantity)}`;

  for (const [index, removal] of refresh.removals.entries()) {
    const group = removalGroups.get(removal.asset_key) ?? {
      name: removal.name,
      rows: [],
    };
    group.rows.push({
      key: `${removal.asset_key}-${removal.trade_date}-${index}`,
      trade: trade(removal.kind, removal.quantity),
      date: removal.trade_date,
      labels: removal.labels,
    });
    removalGroups.set(removal.asset_key, group);
  }

  return {
    redated: refresh.redated.map((row, index) => {
      const updated = row.old_date === row.new_date;
      return {
        key: `${row.asset_key}-${row.old_date}-${index}`,
        name: row.name,
        trade: trade(row.kind, row.quantity),
        dates: updated ? row.old_date : `${row.old_date} → ${row.new_date}`,
        updated,
      };
    }),
    removalGroups: [...removalGroups.entries()],
    removalCount: formatGroupedNumber(refresh.removal_count),
    absentKindNotices: refresh.kept_absent_kinds.map(({ kind, count }) => {
      const name = kindNames[kind];
      const rows = count === 1 ? "row" : "rows";
      return {
        kind,
        count: formatGroupedNumber(count),
        description: `${name} ${rows} kept because the export contains no ${name} rows.`,
      };
    }),
    fills: refresh.fills.map((row, index) => ({
      key: `${row.asset_key}-${row.trade_date}-${index}`,
      name: row.name,
      trade: trade(row.kind, row.quantity),
      date: row.trade_date,
      rate: row.fx_rate_to_base,
      value: row.source_value,
      currency: row.source_currency,
      brokerage: row.brokerage,
      brokerageCurrency: row.brokerage_currency,
    })),
  };
}
