import { type ReactNode, useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { useGains, usePortfolioValueHistory } from "../api/queries";
import type { DateRange, GainsRow } from "../api/types";
import { compactPriceFormat } from "./chartTheme";
import { type DatePreset, DateRangeSelector } from "./DateRangeSelector";
import {
  dashboardGainsRequest,
  type MoverRow,
  topMovers,
} from "./dashboardSelectors";
import { GainsWaterfall } from "./GainsWaterfall";
import { LedgerEntryInvitation } from "./LedgerEntryInvitation";
import { type GainUnit, PortfolioGainChart } from "./PortfolioGainChart";
import { PortfolioTreemap } from "./PortfolioTreemap";
import { isOneOf, usePersistentSetting } from "./persistence";
import {
  type ChartHeadingPeriod,
  chartPanelHeading,
  displayedGainsPeriod,
  ledgerHasNoTransactions,
  type PeriodGainSeries,
  type PeriodGainStatus,
  periodGainSeries,
  periodHeading,
  periodValueSeries,
  referenceEdgeTag,
  valueHistoryWindow,
} from "./portfolioValueViewModel";
import { loadReturnMethod } from "./returnMethodPreference";
import { TimeSeriesChart } from "./TimeSeriesChart";
import { useAppMode } from "./useAppMode";
import {
  formatGroupedNumber,
  SummaryAvailabilityValue,
} from "./valuationDisplay";
import { periodWaterfallView } from "./waterfallViewModel";

export interface DashboardProps {
  selectedDatePreset: DatePreset;
  customRange: DateRange;
  valuationDate: string | null;
  onDatePresetChange: (datePreset: DatePreset) => void;
  onDateRangeChange: (dateRange: DateRange) => void;
}

export function Dashboard({
  selectedDatePreset,
  customRange,
  valuationDate,
  onDatePresetChange,
  onDateRangeChange,
}: DashboardProps) {
  const [method] = useState(() => loadReturnMethod());
  const gainsQuery = useGains(
    dashboardGainsRequest(selectedDatePreset, customRange, method),
  );
  const valueHistory = usePortfolioValueHistory();
  const displayedPeriod = displayedGainsPeriod(
    selectedDatePreset,
    gainsQuery.data?.report_period,
    gainsQuery.isPlaceholderData,
  );

  return (
    <section className="dashboard" aria-label="Portfolio dashboard">
      <DashboardChartPanel
        query={valueHistory}
        gainsQuery={gainsQuery}
        displayedPeriod={displayedPeriod}
        selectedDatePreset={selectedDatePreset}
        customRange={customRange}
        valuationDate={valuationDate}
        onDatePresetChange={onDatePresetChange}
        onDateRangeChange={onDateRangeChange}
      />
      <div className="dashboard-row">
        <TopMoversPanel rows={gainsQuery.data?.rows ?? []} />
        <PortfolioWaterfallPanel
          gainsQuery={gainsQuery}
          displayedPeriod={displayedPeriod}
        />
      </div>
    </section>
  );
}

type ChartView = "value" | "gain" | "treemap";

const CHART_VIEW_KEY = "dashboard.chartView";
const CHART_VIEWS: ChartView[] = ["value", "gain", "treemap"];
const isChartView = isOneOf(CHART_VIEWS);

const GAIN_UNIT_KEY = "dashboard.gainUnit";
const GAIN_UNITS: GainUnit[] = ["sek", "percent"];
const isGainUnit = isOneOf(GAIN_UNITS);

function DashboardChartPanel({
  query,
  gainsQuery,
  displayedPeriod,
  selectedDatePreset,
  customRange,
  valuationDate,
  onDatePresetChange,
  onDateRangeChange,
}: {
  query: ReturnType<typeof usePortfolioValueHistory>;
  gainsQuery: ReturnType<typeof useGains>;
  displayedPeriod: ChartHeadingPeriod | null;
  selectedDatePreset: DatePreset;
  customRange: DateRange;
  valuationDate: string | null;
  onDatePresetChange: (datePreset: DatePreset) => void;
  onDateRangeChange: (dateRange: DateRange) => void;
}) {
  const [view, setView] = usePersistentSetting<ChartView>(
    CHART_VIEW_KEY,
    isChartView,
    "value",
  );
  const { canMutate } = useAppMode();
  const [unit, setUnit] = usePersistentSetting<GainUnit>(
    GAIN_UNIT_KEY,
    isGainUnit,
    "sek",
  );

  const isGain = view === "gain";
  const reportPeriod = gainsQuery.data?.report_period;
  // While the gains query serves the previous selection's response, the panel
  // must not claim the newly selected period.
  const periodIsStale = gainsQuery.isPlaceholderData;

  const range = useMemo<DateRange>(
    () => ({
      startDate: reportPeriod?.start_date ?? null,
      endDate: reportPeriod?.end_date ?? null,
    }),
    [reportPeriod],
  );
  const historyWindow = useMemo(
    () =>
      valueHistoryWindow(
        query.data?.points ?? [],
        range,
        query.data?.start_date ?? null,
      ),
    [query.data, range],
  );
  const valueSeries = useMemo(
    () => periodValueSeries(historyWindow),
    [historyWindow],
  );
  const gain = useMemo(() => periodGainSeries(historyWindow), [historyWindow]);

  const investedEdgeTag = useMemo(() => {
    if (isGain) return undefined;

    const tag = referenceEdgeTag(valueSeries.value, valueSeries.invested);
    if (!tag) return undefined;

    const amount = compactPriceFormat.formatter(tag.value);
    return {
      side: tag.side,
      label: `Invested ${amount}`,
      description: `Net invested capital is ${amount} SEK, ${tag.side} the visible range`,
    };
  }, [isGain, valueSeries]);

  const heading = chartPanelHeading({
    view: isGain ? "gain" : "value",
    unit,
    period: displayedPeriod,
  });

  const showsApproximate = isGain && unit === "percent" && gain.approximate;

  const chartControls = (
    <div className="chart-controls">
      <DateRangeSelector
        customRange={customRange}
        selectedDatePreset={selectedDatePreset}
        onDatePresetChange={onDatePresetChange}
        onDateRangeChange={onDateRangeChange}
        valuationDate={valuationDate}
        ariaLabel="Dashboard date range"
      />
      <fieldset className="segmented-control">
        <legend className="sr-only">Chart view</legend>
        {CHART_VIEWS.map((v) => (
          <button
            key={v}
            type="button"
            className={view === v ? "active" : undefined}
            aria-pressed={view === v}
            onClick={() => setView(v)}
          >
            {v[0].toUpperCase() + v.slice(1)}
          </button>
        ))}
      </fieldset>
      {isGain ? (
        <fieldset className="segmented-control">
          <legend className="sr-only">Gain unit</legend>
          {GAIN_UNITS.map((u) => (
            <button
              key={u}
              type="button"
              className={unit === u ? "active" : undefined}
              aria-pressed={unit === u}
              aria-label={u === "percent" ? "Percent" : undefined}
              onClick={() => setUnit(u)}
            >
              {u === "percent" ? "%" : "SEK"}
            </button>
          ))}
        </fieldset>
      ) : null}
    </div>
  );

  const metaChips = (
    <>
      {periodIsStale ? (
        <span className="status-chip compact">Updating</span>
      ) : null}
      {historyWindow.incompleteCount > 0 ? (
        <span className="status-chip warning compact">
          {historyWindow.incompleteCount} days had missing inputs
        </span>
      ) : null}
      {showsApproximate ? (
        <span className="status-chip warning compact">Approximate</span>
      ) : null}
      {isGain && gain.investedUnavailableAfter ? (
        <span className="status-chip warning compact">
          Gain unavailable after {gain.investedUnavailableAfter} — a trade is
          missing its exchange rate.
        </span>
      ) : null}
      {isGain && gain.incomeUnavailableAfter ? (
        <span className="status-chip warning compact">
          Gain unavailable after {gain.incomeUnavailableAfter} — a dividend has
          no amount or exchange rate.
        </span>
      ) : null}
    </>
  );

  function panel(children: ReactNode, chips: ReactNode = null) {
    return (
      <section
        className="panel chart-panel"
        aria-label={isGain ? "Portfolio gain" : "Portfolio value"}
      >
        <div className="chart-meta">
          <div className="chart-meta-title">
            <h2>{heading}</h2>
            {chips}
          </div>
          {chartControls}
        </div>
        {children}
      </section>
    );
  }

  if (view === "treemap") {
    return (
      <section className="panel chart-panel" aria-label="Portfolio map">
        <div className="chart-meta">
          <div className="chart-meta-title">
            <h2>Portfolio map</h2>
          </div>
          {chartControls}
        </div>
        {gainsQuery.isPending ? (
          <div className="chart-band">
            <div className="skeleton-bar" />
          </div>
        ) : gainsQuery.isError ? (
          <div className="chart-band error">
            <p className="down">Could not load holdings data.</p>
            <button
              type="button"
              className="button outline"
              onClick={() => void gainsQuery.refetch()}
            >
              Retry
            </button>
          </div>
        ) : (
          <PortfolioTreemap rows={gainsQuery.data?.rows ?? []} />
        )}
      </section>
    );
  }

  if (gainsQuery.isPending || query.isPending) {
    return panel(
      <div className="chart-band">
        <div className="skeleton-bar" />
      </div>,
    );
  }

  // Without a resolved period there is no range to plot. Falling back to
  // unbounded lifetime history under a period-named heading would be a lie.
  //
  // A failed request still counts even when a previous selection's response is
  // being held: without this the panel would keep plotting the old range under
  // an Updating chip indefinitely, with no way to retry.
  if (gainsQuery.isError || !reportPeriod) {
    return panel(
      <div className="chart-band error">
        <p className="down">Could not work out the selected period.</p>
        <button
          type="button"
          className="button outline"
          onClick={() => void gainsQuery.refetch()}
        >
          Retry
        </button>
      </div>,
    );
  }

  if (query.isError) {
    return panel(
      <div className="chart-band error">
        <p className="down">Could not load portfolio value.</p>
        <button
          type="button"
          className="button outline"
          onClick={() => void query.refetch()}
        >
          Retry
        </button>
      </div>,
    );
  }

  if (ledgerHasNoTransactions(query.data)) {
    return panel(
      <div className="chart-band muted ledger-empty-state">
        <span className="chart-band-label">
          No transactions yet.{" "}
          <LedgerEntryInvitation variant="elsewhere" canMutate={canMutate} />
        </span>
      </div>,
      metaChips,
    );
  }

  const caption = (
    <p className="chart-caption">
      {isGain && unit === "percent"
        ? "How your holdings performed over the selected period — money you added or took out does not move this line. The percentages in the portfolio summary and on the Gains page answer a different question: how your money performed."
        : "Gain earned since the start of the selected period. Money you added or took out is not counted as gain."}
      {showsApproximate
        ? " This percentage is a close estimate. Trades or dividend payments can make returns harder to measure when prices are missing."
        : null}
    </p>
  );

  if (isGain) {
    if (gain.status !== "available") {
      return panel(
        <div className="chart-band muted">
          <span className="chart-band-label">
            {GAIN_UNAVAILABLE_MESSAGES[gain.status](gain)}
          </span>
        </div>,
        metaChips,
      );
    }

    return panel(
      <>
        <div className="chart-legend" aria-hidden="true">
          <span className="chart-legend-item gain">
            {unit === "percent"
              ? "Performance this period (%)"
              : "Gain this period (SEK)"}
          </span>
        </div>
        <PortfolioGainChart
          data={unit === "percent" ? gain.percent : gain.sek}
          ariaLabel={
            unit === "percent"
              ? "Portfolio performance over the selected period, in percent"
              : "Portfolio gain over the selected period, in SEK"
          }
          visibleStart={gain.originDate ?? undefined}
          unit={unit}
          height={280}
        />
        {gain.endsEarlyAt ? (
          <p className="chart-caption">
            Chart ends {gain.endsEarlyAt} — no valued holdings after that date.
          </p>
        ) : null}
        {caption}
      </>,
      metaChips,
    );
  }

  if (valueSeries.value.length === 0) {
    return panel(
      <div className="chart-band muted">
        <span className="chart-band-label">
          No portfolio history in this interval
        </span>
      </div>,
      metaChips,
    );
  }

  return panel(
    <>
      <div className="chart-legend" aria-hidden="true">
        <span className="chart-legend-item value">Value</span>
        <span className="chart-legend-item invested">Invested capital</span>
      </div>
      <TimeSeriesChart
        data={valueSeries.value}
        referenceData={valueSeries.invested}
        ariaLabel="Portfolio value over time in SEK, with net invested capital reference line"
        visibleStart={range.startDate ?? query.data?.start_date ?? undefined}
        edgeTag={investedEdgeTag}
        height={280}
        compactValueAxis
      />
    </>,
    metaChips,
  );
}

const GAIN_UNAVAILABLE_MESSAGES: Record<
  Exclude<PeriodGainStatus, "available">,
  (gain: PeriodGainSeries) => string
> = {
  no_history: () => "No portfolio history in this interval",
  all_incomplete: () =>
    "Every day in this period is missing prices for at least one holding, so gain cannot be measured. Refreshing prices may fill this in.",
  unknown_opening: () =>
    "The portfolio's value at the start of this period is not known, so gain for this period cannot be measured. Choose a range that starts earlier.",
  missing_trade_fx: (gain) =>
    `Gain cannot be shown: a trade in a foreign currency has no exchange rate for its trade date, so the money you put in is unknown from ${gain.investedUnavailableFrom} onwards.`,
  missing_dividend_amount: () =>
    "Gain cannot be shown because a dividend has no amount or exchange rate.",
};

function TopMoversPanel({ rows }: { rows: GainsRow[] }) {
  const { gainers, losers } = topMovers(rows);
  if (gainers.length === 0 && losers.length === 0) {
    return null;
  }

  return (
    <section className="panel asset-panel" aria-label="Top movers">
      <h2>Top movers</h2>
      <div className="movers-grid">
        <MoverList title="Gainers" movers={gainers} />
        <MoverList title="Losers" movers={losers} />
      </div>
    </section>
  );
}

function PortfolioWaterfallPanel({
  gainsQuery,
  displayedPeriod,
}: {
  gainsQuery: ReturnType<typeof useGains>;
  displayedPeriod: ChartHeadingPeriod | null;
}) {
  const data = gainsQuery.data;
  const name = periodHeading(displayedPeriod);
  const title = name ? `Portfolio gains, ${name}` : "Portfolio gains";
  const isUpdating = gainsQuery.isPlaceholderData;
  const excludedRows = data?.period_waterfall.excluded_rows ?? 0;
  const headerRight =
    isUpdating || excludedRows > 0 ? (
      <>
        {isUpdating ? (
          <span className="status-chip compact">Updating</span>
        ) : null}
        {excludedRows > 0 ? (
          <span className="status-chip warning compact">
            {formatGroupedNumber(excludedRows)} incomplete
          </span>
        ) : null}
      </>
    ) : undefined;

  function panel(children: ReactNode, chips?: ReactNode) {
    return (
      <section className="panel dashboard-waterfall" aria-label={title}>
        <div className="gains-waterfall-header">
          <h2>{title}</h2>
          {chips ? (
            <div className="gains-waterfall-header-right">{chips}</div>
          ) : null}
        </div>
        {children}
      </section>
    );
  }

  if (gainsQuery.isPending) {
    return panel(
      <div className="chart-band">
        <div className="skeleton-bar" />
      </div>,
    );
  }

  if (gainsQuery.isError) {
    return panel(
      <div className="chart-band error">
        <p className="down">Could not load portfolio gains.</p>
        <button
          type="button"
          className="button outline"
          onClick={() => void gainsQuery.refetch()}
        >
          Retry
        </button>
      </div>,
    );
  }

  const view = data
    ? periodWaterfallView(
        data.period_waterfall,
        data.totals,
        data.percentage_method,
        data.display_percent_kind,
      )
    : null;
  const flowSummary = view?.flowSummary.length ? (
    <p className="wf-flow-summary">
      {view.flowSummary.map(({ key, label, value }, index) => (
        <span key={key}>
          {index > 0 ? " · " : null}
          {label} <SummaryAvailabilityValue value={value} tone="plain" />
        </span>
      ))}
    </p>
  ) : null;

  if (
    !view ||
    data?.period_waterfall.total_return_base.status !== "available"
  ) {
    return panel(
      <>
        {flowSummary}
        <p className="board-state muted">
          No valued holdings in this interval.
        </p>
      </>,
      headerRight,
    );
  }

  return (
    <GainsWaterfall
      view={view}
      title={title}
      className="panel dashboard-waterfall"
      headerRight={headerRight}
      headerBelow={flowSummary}
      percentHeading={view.percentHeading}
      caption={view.caption}
    />
  );
}

function MoverList({ title, movers }: { title: string; movers: MoverRow[] }) {
  return (
    <div className="mover-list">
      <h3>{title}</h3>
      {movers.length === 0 ? (
        <p className="asset-subtle">-</p>
      ) : (
        <ul>
          {movers.map((mover) => {
            const name = mover.instrument.name.trim();
            const symbol = mover.instrument.symbol.trim();
            const primary = name || symbol;
            const showSymbol = symbol.length > 0 && symbol !== primary;
            return (
              <li key={mover.instrument.id}>
                <span className="mover-identity">
                  <Link
                    className="instrument-link"
                    to={`/asset/${mover.instrument.id}`}
                  >
                    {primary}
                  </Link>
                  {showSymbol ? (
                    <span className="mover-isin">{symbol}</span>
                  ) : null}
                </span>
                <span
                  className={mover.percent >= 0 ? "up number" : "down number"}
                >
                  {mover.percent >= 0 ? "+" : ""}
                  {formatGroupedNumber(mover.percent.toFixed(2))}%
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
