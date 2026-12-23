import {
  createColumnHelper,
  flexRender,
  type SortingState,
  useTable,
} from "@tanstack/react-table";
import { ChevronDown, ChevronUp, CircleHelp } from "lucide-react";
import {
  type Dispatch,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ConvictionChange } from "../api/queries";
import type {
  AvailabilityValue,
  Conviction,
  ConvictionTarget,
  Holding,
} from "../api/types";
import { CompanyFigureValue } from "./CompanyFigureValue";
import {
  CONVICTION_OPTIONS,
  type ConvictionEditAction,
  type ConvictionEdits,
  convictionChangeCount,
  convictionEditsStatus,
  convictionLabel,
  effectiveConviction,
  holdingConvictionSearchText,
  holdingValueSortField,
  targetGapBar,
  targetGapPercentField,
  watchlistTargetsHint,
} from "./holdingsConviction";
import {
  compareFundamentals,
  holdingFundamentalsView,
  holdingReportSortField,
  holdingValuationSortField,
} from "./holdingsFundamentals";
import { InstrumentCell } from "./InstrumentCell";
import { usePersistentSorting } from "./persistence";
import { TargetGapBarView } from "./TargetGapBarView";
import { DATA_TABLE_FEATURES } from "./tableFeatures";
import {
  AvailabilityValueCell,
  availabilitySortRows,
  FormattedNumber,
  formatGroupedNumber,
  isAvailable,
  parseFiniteNumber,
  reasonSummary,
  unavailableChipLabel,
  unavailableValue,
} from "./valuationDisplay";

interface HoldingsTableMeta {
  edits: ConvictionEdits;
  canEditConviction: boolean;
  revision: string;
  dispatchEdits?: Dispatch<ConvictionEditAction>;
}

export interface ConvictionEditing {
  edits: ConvictionEdits;
  pendingChanges: ConvictionChange[];
  /** The data revision of the shown holdings. */
  revision: string;
  dispatch: Dispatch<ConvictionEditAction>;
  onSave: () => void;
  isSaving: boolean;
  error: string | null;
}

export interface HoldingsTableHighlightRequest {
  instrumentId: number;
  token: number;
}

interface RowView {
  holding: Holding;
  search: string;
}

const columnHelper = createColumnHelper<typeof DATA_TABLE_FEATURES, RowView>();
// Unrounded: rounding happens only on display, so the total adds exact shares.
type PortfolioPercentage = AvailabilityValue<number>;
const HOLDINGS_SORTING_KEY = "holdings.sorting";
const DEFAULT_SORTING: SortingState = [{ id: "value", desc: true }];
const SORTABLE_COLUMN_IDS = new Set([
  "instrument",
  "quantity",
  "cost",
  "value",
  "pnl",
  "target",
  "valuation",
  "report",
]);

interface HoldingsColumnHeader {
  label: string;
  description: string;
}

const HOLDINGS_COLUMN_HEADERS: Record<string, HoldingsColumnHeader> = {
  instrument: {
    label: "Instrument",
    description: "The instrument name and display ticker.",
  },
  quantity: {
    label: "Qty",
    description: "The number of shares or units currently held.",
  },
  cost: {
    label: "Cost",
    description:
      "Average purchase price per unit (top) and total purchase cost (bottom), both in the instrument's trading currency.",
  },
  value: {
    label: "Value (SEK)",
    description:
      "Current market value in SEK (top) and the holding's share of the portfolio (bottom).",
  },
  pnl: {
    label: "P&L (SEK)",
    description:
      "Unrealized profit or loss in SEK: current market value minus cost basis, including brokerage fees and currency effects (top), with the return on cost basis below.",
  },
  target: {
    label: "Target & conviction",
    description:
      "Current value minus the conviction target, as a percentage of the target. Green/right is above target; red/left is below target. Sorts by signed gap percent. Low, Medium, and High use 1x, 2x, and 4x target weights; Other has no target. The target value in SEK appears beneath the selector.",
  },
  valuation: {
    label: "P/E·P/S",
    description:
      "Price to trailing earnings (top) and sales (bottom), shown to one decimal. Sorts by P/E. ~ means approximate, with the reason on hover; n/a means not applicable; — means unavailable, with the reason on hover. Missing values sort last.",
  },
  report: {
    label: "Next report",
    description:
      "Next report date and days away, sorted soonest first. confirmed means company-announced; Nasdaq expected means Nasdaq's estimate; est. means the app's estimate. n/a means not applicable; — means unavailable, with the reason on hover. Dates without a day count sort last.",
  },
};

interface HoldingsSummary {
  marketValueBase: AvailabilityValue<string>;
  portfolioPercentage: PortfolioPercentage;
  unrealizedGainBase: AvailabilityValue<string>;
  unrealizedGainPercent: AvailabilityValue<string>;
  excludedMarketValueRows: number;
  excludedPnlRows: number;
}

function valuationUnavailableReasons(holding: Holding): string[] {
  return [
    ...(holding.valuation?.market_value_base.status === "unavailable"
      ? holding.valuation.market_value_base.reasons
      : []),
    ...(holding.valuation?.unrealized_gain_base.status === "unavailable"
      ? holding.valuation.unrealized_gain_base.reasons
      : []),
    ...(holding.valuation?.unrealized_gain_percent.status === "unavailable"
      ? holding.valuation.unrealized_gain_percent.reasons
      : []),
  ];
}

function valuationMissingChip(holding: Holding) {
  const reasons = holding.valuation ? valuationUnavailableReasons(holding) : [];

  return (
    <span
      className="status-chip warning"
      title={
        reasons.length > 0 ? reasonSummary([...new Set(reasons)]) : undefined
      }
    >
      {unavailableChipLabel(reasons)}
    </span>
  );
}

function blankMetricCell() {
  return <span className="status-empty" aria-hidden="true" />;
}

function costCell(holding: Holding) {
  if (holding.row_kind === "watchlist") {
    return blankMetricCell();
  }

  if (holding.base === null) {
    return valuationMissingChip(holding);
  }

  const averageCostNative = holding.average_cost_native;
  const costBasisNative = holding.cost_basis_native;
  if (averageCostNative === null || costBasisNative === null) {
    return valuationMissingChip(holding);
  }

  const currency = holding.instrument.currency;
  return (
    <div className="metric-stack">
      <span className="number">
        <FormattedNumber value={averageCostNative} prefix={currency} />
      </span>
      <span className="metric-subtle">
        <FormattedNumber value={costBasisNative} prefix={currency} />
      </span>
    </div>
  );
}

function holdingCostSortField(holding: Holding): AvailabilityValue<string> {
  if (holding.row_kind === "watchlist") {
    return { status: "available", value: "0.00" };
  }

  return holding.cost_basis_native === null
    ? unavailableValue("cost_basis_unavailable")
    : { status: "available", value: holding.cost_basis_native };
}

function valueCell(holding: Holding, percentage: PortfolioPercentage) {
  if (holding.row_kind === "watchlist") {
    return blankMetricCell();
  }

  const valuation = holding.valuation;
  if (!valuation || !isAvailable(valuation.market_value_base)) {
    return valuationMissingChip(holding);
  }
  return (
    <div className="metric-stack">
      <AvailabilityValueCell value={valuation.market_value_base} />
      <span className="metric-subtle">
        {portfolioPercentageCell(percentage)}
      </span>
    </div>
  );
}

function pnlCell(holding: Holding) {
  if (holding.row_kind === "watchlist") {
    return blankMetricCell();
  }

  const valuation = holding.valuation;
  // Gating on market_value_base availability is equivalent to gating on gain
  // availability: the backend derives unrealized_gain_base from market value
  // (backend/src/domain/valuation.rs), so an available gain with an unavailable
  // market value cannot occur. This keeps the guard aligned with the `pnl`
  // column sorting on unrealized_gain_base.
  if (!valuation || !isAvailable(valuation.market_value_base)) {
    return valuationMissingChip(holding);
  }
  return (
    <div className="metric-stack">
      <AvailabilityValueCell
        value={valuation.unrealized_gain_base}
        tone="signed"
        unavailableLabel="Missing"
      />
      <span className="metric-subtle">
        <AvailabilityValueCell
          value={valuation.unrealized_gain_percent}
          suffix="%"
          tone="signed"
          unavailableLabel="Missing"
        />
      </span>
    </div>
  );
}

const numericColumns = new Set([
  "quantity",
  "cost",
  "value",
  "pnl",
  "target",
  "valuation",
]);

function marketValueNumber(holding: Holding): number | null {
  const marketValue = holding.valuation?.market_value_base;
  if (marketValue?.status !== "available") {
    return null;
  }

  const parsed = Number(marketValue.value);
  return Number.isFinite(parsed) ? parsed : null;
}

function computePortfolioPercentages(
  holdings: Holding[],
): Map<number, PortfolioPercentage> {
  const marketValues = holdings.map((holding) => marketValueNumber(holding));
  // This display-only weight intentionally uses frontend float math.
  const totalMarketValue = marketValues.reduce<number>(
    (sum, value) => sum + (value ?? 0),
    0,
  );

  const percentages = new Map<number, PortfolioPercentage>();
  const canComputePercentages = totalMarketValue > 0;

  holdings.forEach((holding, index) => {
    const marketValue = marketValues[index];
    if (marketValue === null || !canComputePercentages) {
      percentages.set(
        holding.instrument.id,
        unavailableValue("valuation_unavailable"),
      );
      return;
    }

    percentages.set(holding.instrument.id, {
      status: "available",
      value: (marketValue / totalMarketValue) * 100,
    });
  });

  return percentages;
}

function portfolioPercentageCell(value: PortfolioPercentage) {
  if (value.status === "available") {
    return (
      <span className="number">
        {formatGroupedNumber(value.value.toFixed(1))}%
      </span>
    );
  }

  return (
    <span title="Excluded from portfolio weight (valuation unavailable)">
      --
    </span>
  );
}

function availableNumber(
  value: AvailabilityValue<string> | undefined,
): number | null {
  if (!value || value.status === "unavailable") {
    return null;
  }

  return parseFiniteNumber(value.value);
}

function holdingCostBasisBaseNumber(holding: Holding): number | null {
  if (holding.base === null || holding.base.status !== "available") {
    return null;
  }

  return parseFiniteNumber(holding.base.cost_basis_base);
}

function moneyValue(value: number): AvailabilityValue<string> {
  return { status: "available", value: value.toFixed(2) };
}

function percentValue(
  value: number,
  fractionDigits: number,
): AvailabilityValue<string> {
  return { status: "available", value: value.toFixed(fractionDigits) };
}

function computeHoldingsSummary(
  rows: RowView[],
  portfolioPercentages: Map<number, PortfolioPercentage>,
): HoldingsSummary {
  let marketValueBase = 0;
  let marketValueCount = 0;
  let portfolioPercentage = 0;
  let portfolioPercentageCount = 0;
  let unrealizedGainBase = 0;
  let pnlCostBasisBase = 0;
  let pnlCount = 0;

  for (const { holding } of rows) {
    const currentMarketValue = availableNumber(
      holding.valuation?.market_value_base,
    );
    if (currentMarketValue !== null) {
      marketValueBase += currentMarketValue;
      marketValueCount += 1;
    }

    const share = portfolioPercentages.get(holding.instrument.id);
    if (share?.status === "available") {
      portfolioPercentage += share.value;
      portfolioPercentageCount += 1;
    }

    const currentUnrealizedGain = availableNumber(
      holding.valuation?.unrealized_gain_base,
    );
    const currentCostBasisBase = holdingCostBasisBaseNumber(holding);
    if (currentUnrealizedGain !== null && currentCostBasisBase !== null) {
      unrealizedGainBase += currentUnrealizedGain;
      pnlCostBasisBase += currentCostBasisBase;
      pnlCount += 1;
    }
  }

  const excludedMarketValueRows = rows.length - marketValueCount;
  const excludedPnlRows = rows.length - pnlCount;

  return {
    marketValueBase:
      marketValueCount > 0
        ? moneyValue(marketValueBase)
        : unavailableValue("valuation_unavailable"),
    portfolioPercentage:
      portfolioPercentageCount > 0
        ? { status: "available", value: portfolioPercentage }
        : unavailableValue("valuation_unavailable"),
    unrealizedGainBase:
      pnlCount > 0
        ? moneyValue(unrealizedGainBase)
        : unavailableValue("valuation_unavailable"),
    unrealizedGainPercent:
      pnlCount > 0 && pnlCostBasisBase !== 0
        ? percentValue((unrealizedGainBase / pnlCostBasisBase) * 100, 2)
        : unavailableValue("base_cost_basis_unavailable"),
    excludedMarketValueRows,
    excludedPnlRows,
  };
}

function summaryTitle(excludedRows: number): string | undefined {
  return excludedRows > 0
    ? `${formatGroupedNumber(excludedRows)} rows excluded from this summary`
    : undefined;
}

function holdingsSummaryPnlCell(summary: HoldingsSummary) {
  return (
    <div className="metric-stack" title={summaryTitle(summary.excludedPnlRows)}>
      <AvailabilityValueCell value={summary.unrealizedGainBase} tone="signed" />
      {summary.unrealizedGainBase.status === "available" ? (
        <span className="metric-subtle">
          <AvailabilityValueCell
            value={summary.unrealizedGainPercent}
            suffix="%"
            tone="signed"
          />
        </span>
      ) : null}
    </div>
  );
}

function convictionCell(holding: Holding, meta: HoldingsTableMeta) {
  const saved = holding.instrument.conviction;
  const value = effectiveConviction(holding, meta.edits);
  const dirty = value !== saved;
  const name =
    holding.instrument.name.trim() ||
    holding.instrument.ticker ||
    "Unnamed instrument";
  const targetValue = holding.conviction_target.target_value_base;
  return (
    <div className="conviction-stack">
      <select
        className={dirty ? "conviction-select dirty" : "conviction-select"}
        value={value}
        disabled={!meta.canEditConviction}
        aria-label={`Conviction for ${name}`}
        title={dirty ? `Unsaved change from ${saved}` : undefined}
        onChange={(event) =>
          meta.dispatchEdits?.({
            type: "stage",
            instrumentId: holding.instrument.id,
            name,
            saved,
            conviction: event.target.value as Conviction,
            revision: meta.revision,
          })
        }
      >
        {CONVICTION_OPTIONS.map((option) => (
          <option key={option} value={option}>
            {convictionLabel(option)}
          </option>
        ))}
      </select>
      {targetValue.status === "available" ? (
        <span className="metric-subtle">
          <FormattedNumber value={targetValue.value} />
        </span>
      ) : null}
    </div>
  );
}

function targetCell(target: ConvictionTarget) {
  const bar = targetGapBar(target);
  // No computable gap (no target / excluded / unavailable): empty cell.
  if (!bar) {
    return null;
  }

  return <TargetGapBarView bar={bar} />;
}

function buildColumns(portfolioPercentages: Map<number, PortfolioPercentage>) {
  return columnHelper.columns([
    columnHelper.accessor((row) => row.holding.instrument.name, {
      id: "instrument",
      header: HOLDINGS_COLUMN_HEADERS.instrument.label,
      cell: (info) => {
        const { id, ticker, name } = info.row.original.holding.instrument;
        return <InstrumentCell instrumentId={id} name={name} ticker={ticker} />;
      },
    }),
    columnHelper.accessor((row) => row.holding.quantity, {
      id: "quantity",
      header: HOLDINGS_COLUMN_HEADERS.quantity.label,
      cell: (info) => formatGroupedNumber(info.getValue()),
    }),
    columnHelper.accessor((row) => holdingCostSortField(row.holding), {
      id: "cost",
      header: HOLDINGS_COLUMN_HEADERS.cost.label,
      sortFn: availabilitySortRows,
      cell: (info) => costCell(info.row.original.holding),
    }),
    columnHelper.accessor((row) => holdingValueSortField(row.holding), {
      id: "value",
      header: HOLDINGS_COLUMN_HEADERS.value.label,
      sortFn: availabilitySortRows,
      cell: (info) =>
        valueCell(
          info.row.original.holding,
          portfolioPercentages.get(info.row.original.holding.instrument.id) ??
            unavailableValue("valuation_unavailable"),
        ),
    }),
    columnHelper.accessor(
      (row) =>
        row.holding.valuation?.unrealized_gain_base ??
        unavailableValue("valuation_unavailable"),
      {
        id: "pnl",
        header: HOLDINGS_COLUMN_HEADERS.pnl.label,
        sortFn: availabilitySortRows,
        cell: (info) => pnlCell(info.row.original.holding),
      },
    ),
    columnHelper.accessor(
      (row) => targetGapPercentField(row.holding.conviction_target),
      {
        id: "target",
        header: HOLDINGS_COLUMN_HEADERS.target.label,
        sortFn: availabilitySortRows,
        cell: (info) => (
          <div className="target-conviction">
            <div className="holding-gap-slot">
              {targetCell(info.row.original.holding.conviction_target)}
            </div>
            {convictionCell(
              info.row.original.holding,
              info.table.options.meta as HoldingsTableMeta,
            )}
          </div>
        ),
      },
    ),
    columnHelper.accessor((row) => holdingValuationSortField(row.holding), {
      id: "valuation",
      header: HOLDINGS_COLUMN_HEADERS.valuation.label,
      sortUndefined: "last",
      sortDescFirst: false,
      sortFn: (left, right, id) =>
        compareFundamentals(left.getValue(id), right.getValue(id)),
      cell: (info) => {
        const value = holdingFundamentalsView(info.row.original.holding);
        return (
          <div className="metric-stack">
            <CompanyFigureValue value={value.pe} label="P/E" />
            <span className="metric-subtle">
              <CompanyFigureValue value={value.ps} label="P/S" />
            </span>
          </div>
        );
      },
    }),
    columnHelper.accessor((row) => holdingReportSortField(row.holding), {
      id: "report",
      header: HOLDINGS_COLUMN_HEADERS.report.label,
      sortUndefined: "last",
      sortDescFirst: false,
      sortFn: (left, right, id) =>
        compareFundamentals(left.getValue(id), right.getValue(id)),
      cell: (info) => (
        <CompanyFigureValue
          value={holdingFundamentalsView(info.row.original.holding).report}
          label="Next report"
        />
      ),
    }),
  ]);
}

function holdingSearchText(holding: Holding): string {
  const base = holding.base;
  return [
    holding.instrument.symbol,
    holding.instrument.ticker ?? "",
    holding.instrument.name,
    holding.instrument.exchange,
    holding.instrument.currency,
    holding.instrument.type,
    holding.quantity.toString(),
    holding.average_cost_native ?? "",
    holding.cost_basis_native ?? "",
    base?.status ?? "",
    ...(base?.status === "unavailable"
      ? base.reasons.map((reason) => reason.code)
      : []),
    holding.valuation?.market_value_base.status === "available"
      ? holding.valuation.market_value_base.value
      : "",
    holding.valuation?.unrealized_gain_base.status === "available"
      ? holding.valuation.unrealized_gain_base.value
      : "",
    holding.valuation?.unrealized_gain_percent.status === "available"
      ? holding.valuation.unrealized_gain_percent.value
      : "",
    holdingConvictionSearchText(holding),
  ]
    .join(" ")
    .toLowerCase();
}

export function HoldingsTable({
  holdings,
  filter,
  onFilterChange,
  includeWatchlist = false,
  onIncludeWatchlistChange,
  hiddenWatchlistPoolCount = 0,
  highlightRequest = null,
  convictionEditing = null,
}: {
  holdings: Holding[];
  filter: string;
  onFilterChange: (filter: string) => void;
  includeWatchlist?: boolean;
  onIncludeWatchlistChange?: (includeWatchlist: boolean) => void;
  hiddenWatchlistPoolCount?: number;
  highlightRequest?: HoldingsTableHighlightRequest | null;
  /** Null when convictions are read-only. */
  convictionEditing?: ConvictionEditing | null;
}) {
  const [sorting, handleSortingChange] = usePersistentSorting(
    HOLDINGS_SORTING_KEY,
    SORTABLE_COLUMN_IDS,
    DEFAULT_SORTING,
  );
  const columnHelpId = useId();
  const rowRefs = useRef(new Map<number, HTMLTableRowElement>());
  const [activeHighlight, setActiveHighlight] =
    useState<HoldingsTableHighlightRequest | null>(null);
  const lastHandledToken = useRef<number | null>(null);
  const pendingChanges = convictionEditing?.pendingChanges ?? [];
  const dirty = pendingChanges.length > 0;
  const isSaving = convictionEditing?.isSaving ?? false;
  const tableRows = useMemo<RowView[]>(
    () =>
      holdings.map((holding) => ({
        holding,
        search: holdingSearchText(holding),
      })),
    [holdings],
  );
  const portfolioPercentages = useMemo(
    () => computePortfolioPercentages(holdings),
    [holdings],
  );
  const columns = useMemo(
    () => buildColumns(portfolioPercentages),
    [portfolioPercentages],
  );
  const meta: HoldingsTableMeta = {
    edits: convictionEditing?.edits ?? {},
    canEditConviction: convictionEditing !== null && !isSaving,
    revision: convictionEditing?.revision ?? "",
    dispatchEdits: convictionEditing?.dispatch,
  };
  const table = useTable({
    features: DATA_TABLE_FEATURES,
    data: tableRows,
    columns,
    state: { sorting, globalFilter: filter },
    meta,
    onSortingChange: handleSortingChange,
    globalFilterFn: (row, _columnId, filterValue) =>
      row.original.search.includes(String(filterValue).trim().toLowerCase()),
  });
  const visibleRows = table.getRowModel().rows.map((row) => row.original);
  const summary = computeHoldingsSummary(visibleRows, portfolioPercentages);
  const editsStatus = convictionEditsStatus(
    pendingChanges,
    holdings,
    new Set(visibleRows.map((row) => row.holding.instrument.id)),
  );
  const changeCount = convictionChangeCount(pendingChanges.length);
  const watchlistHint = watchlistTargetsHint(hiddenWatchlistPoolCount);
  const highlightedRow = highlightRequest
    ? (table
        .getRowModel()
        .rows.find(
          (row) =>
            row.original.holding.instrument.id ===
            highlightRequest.instrumentId,
        ) ?? null)
    : null;

  useEffect(() => {
    if (!highlightRequest || !highlightedRow) {
      return;
    }

    if (lastHandledToken.current === highlightRequest.token) {
      return;
    }

    const row = rowRefs.current.get(highlightRequest.instrumentId);
    if (!row) {
      return;
    }

    lastHandledToken.current = highlightRequest.token;
    setActiveHighlight(highlightRequest);
    row.scrollIntoView({ block: "center", behavior: "smooth" });

    const timer = setTimeout(() => setActiveHighlight(null), 1800);
    return () => clearTimeout(timer);
  }, [highlightRequest, highlightedRow]);

  return (
    <>
      <div className="table-toolbar">
        <input
          className="filter-input"
          type="search"
          placeholder="Filter instrument"
          value={filter}
          onChange={(event) => onFilterChange(event.target.value)}
        />
        {onIncludeWatchlistChange ? (
          <div className="toolbar-watchlist">
            <label className="toolbar-check">
              <input
                type="checkbox"
                checked={includeWatchlist}
                onChange={(event) =>
                  onIncludeWatchlistChange(event.target.checked)
                }
              />
              <span>Include watchlist</span>
            </label>
            {watchlistHint && !includeWatchlist ? (
              <span className="toolbar-hint">{watchlistHint}</span>
            ) : null}
          </div>
        ) : null}
        {convictionEditing ? (
          <div className="toolbar-actions">
            {convictionEditing.error ? (
              <span className="toolbar-error down" role="alert">
                {convictionEditing.error}
              </span>
            ) : null}
            <span className="toolbar-unsaved" role="status">
              {editsStatus}
            </span>
            <button
              type="button"
              className="button secondary"
              onClick={() => convictionEditing.dispatch({ type: "discard" })}
              disabled={!dirty || isSaving}
            >
              {dirty ? `Discard ${changeCount}` : "Discard"}
            </button>
            <button
              type="button"
              className="button primary"
              onClick={convictionEditing.onSave}
              disabled={!dirty || isSaving}
            >
              {isSaving
                ? "Saving…"
                : dirty
                  ? `Save ${changeCount}`
                  : "Save changes"}
            </button>
          </div>
        ) : null}
      </div>
      <div className="table-wrap holdings-table">
        <table>
          <thead>
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id}>
                {headerGroup.headers.map((header) => {
                  const sorted = header.column.getIsSorted();
                  const columnHeader =
                    HOLDINGS_COLUMN_HEADERS[header.column.id];
                  const descriptionId = columnHeader
                    ? `${columnHelpId}-${header.column.id}`
                    : undefined;
                  return (
                    <th
                      key={header.id}
                      className={
                        numericColumns.has(header.column.id)
                          ? "sortable number-head"
                          : "sortable"
                      }
                    >
                      <button
                        type="button"
                        className="sort-button"
                        title={columnHeader?.description}
                        aria-describedby={descriptionId}
                        onClick={header.column.getToggleSortingHandler()}
                      >
                        {flexRender(
                          header.column.columnDef.header,
                          header.getContext(),
                        )}
                        {columnHeader ? (
                          <CircleHelp
                            className="column-help-icon"
                            aria-hidden="true"
                            size={12}
                          />
                        ) : null}
                        {sorted === "asc" ? (
                          <ChevronUp aria-hidden="true" size={12} />
                        ) : sorted === "desc" ? (
                          <ChevronDown aria-hidden="true" size={12} />
                        ) : null}
                      </button>
                      {columnHeader ? (
                        <span id={descriptionId} className="sr-only">
                          {columnHeader.description}
                        </span>
                      ) : null}
                    </th>
                  );
                })}
              </tr>
            ))}
          </thead>
          <tbody>
            {table.getRowModel().rows.map((row) => (
              <tr
                key={row.id}
                ref={(element) => {
                  if (element) {
                    rowRefs.current.set(
                      row.original.holding.instrument.id,
                      element,
                    );
                  } else {
                    rowRefs.current.delete(row.original.holding.instrument.id);
                  }
                }}
                className={
                  activeHighlight?.instrumentId ===
                  row.original.holding.instrument.id
                    ? "row-highlighted"
                    : undefined
                }
              >
                {row.getVisibleCells().map((cell) => (
                  <td
                    key={cell.id}
                    className={
                      numericColumns.has(cell.column.id) ? "number" : undefined
                    }
                  >
                    {flexRender(cell.column.columnDef.cell, cell.getContext())}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
          <tfoot>
            <tr>
              <th scope="row">Total</th>
              <td />
              <td />
              <td
                className="number"
                title={summaryTitle(summary.excludedMarketValueRows)}
              >
                <div className="metric-stack">
                  <AvailabilityValueCell
                    value={summary.marketValueBase}
                    prefix="SEK "
                  />
                  <span className="metric-subtle">
                    {portfolioPercentageCell(summary.portfolioPercentage)}
                  </span>
                </div>
              </td>
              <td className="number">{holdingsSummaryPnlCell(summary)}</td>
              {/* Target, ratios and report dates have no totals. */}
              <td />
              <td />
              <td />
            </tr>
          </tfoot>
        </table>
      </div>
    </>
  );
}
