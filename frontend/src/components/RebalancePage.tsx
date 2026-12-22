import { type CSSProperties, useEffect, useReducer } from "react";
import { useRebalancePlan } from "../api/queries";
import { normalizeRebalanceAmount } from "../api/rebalanceAmount";
import { REBALANCE_RANK_BY_VALUES, type RebalanceRankBy } from "../api/types";
import { InstrumentCell } from "./InstrumentCell";
import {
  buildRebalancePageViewModel,
  clampInteger,
  type RebalanceBalanceBarViewModel,
  rankByOptions,
} from "./rebalanceViewModel";
import { type FreshnessKind, StaleSignal } from "./valuationDisplay";

export interface RebalancePageState {
  amountInput: string;
  committedAmount: string | null;
  rankBy: RebalanceRankBy;
  sliderPosition: number;
  lastAvailableRungCount: number | null;
  sliderRestored: boolean;
}

export type RebalancePageAction =
  | { type: "amountInputChanged"; amountInput: string }
  | { type: "amountCommitted"; amount: string | null }
  | { type: "rankByChanged"; rankBy: RebalanceRankBy }
  | { type: "sliderChanged"; sliderPosition: number }
  | { type: "planChanged"; rungCount: number | null };

export const initialState: RebalancePageState = {
  amountInput: "0",
  committedAmount: "0",
  rankBy: "sek",
  sliderPosition: 1,
  lastAvailableRungCount: null,
  sliderRestored: false,
};

const REBALANCE_PAGE_STATE_KEY = "rebalance-page-state";

interface PersistedRebalancePageState {
  committedAmount: string;
  sliderPosition: number;
  rankBy: RebalanceRankBy;
}

function parsePersistedRankBy(value: unknown): RebalanceRankBy {
  return typeof value === "string" &&
    REBALANCE_RANK_BY_VALUES.includes(value as RebalanceRankBy)
    ? (value as RebalanceRankBy)
    : "sek";
}

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

export function loadRebalancePageState(): RebalancePageState {
  const saved = storage()?.getItem(REBALANCE_PAGE_STATE_KEY);
  if (!saved) {
    return initialState;
  }

  try {
    const parsed = JSON.parse(saved) as Partial<PersistedRebalancePageState>;
    const committedAmount = normalizeRebalanceAmount(
      parsed.committedAmount ?? null,
    );
    if (committedAmount === null || typeof parsed.sliderPosition !== "number") {
      return initialState;
    }

    const rankBy = parsePersistedRankBy(parsed.rankBy);

    return {
      amountInput: committedAmount,
      committedAmount,
      rankBy,
      sliderPosition: Math.max(1, Math.trunc(parsed.sliderPosition)),
      lastAvailableRungCount: null,
      sliderRestored: true,
    };
  } catch {
    return initialState;
  }
}

export function saveRebalancePageState(state: RebalancePageState): void {
  if (state.committedAmount === null) {
    return;
  }

  if (!state.sliderRestored && state.lastAvailableRungCount === null) {
    return;
  }

  storage()?.setItem(
    REBALANCE_PAGE_STATE_KEY,
    JSON.stringify({
      committedAmount: state.committedAmount,
      sliderPosition: state.sliderPosition,
      rankBy: state.rankBy,
    } satisfies PersistedRebalancePageState),
  );
}

export function rebalancePageReducer(
  state: RebalancePageState,
  action: RebalancePageAction,
): RebalancePageState {
  switch (action.type) {
    case "amountInputChanged":
      if (state.amountInput === action.amountInput) {
        return state;
      }
      return { ...state, amountInput: action.amountInput };
    case "amountCommitted":
      if (state.committedAmount === action.amount) {
        return state;
      }
      return { ...state, committedAmount: action.amount };
    case "rankByChanged":
      if (state.rankBy === action.rankBy) {
        return state;
      }
      return { ...state, rankBy: action.rankBy };
    case "sliderChanged": {
      const max =
        state.lastAvailableRungCount ?? Math.max(1, action.sliderPosition);
      const sliderPosition = clampInteger(action.sliderPosition, 1, max);
      if (state.sliderPosition === sliderPosition) {
        return state;
      }
      return {
        ...state,
        sliderPosition,
      };
    }
    case "planChanged": {
      if (action.rungCount === null) {
        return state;
      }

      const rungCount = Math.max(1, Math.trunc(action.rungCount));
      const sliderPosition =
        state.lastAvailableRungCount === null && !state.sliderRestored
          ? rungCount
          : clampInteger(state.sliderPosition, 1, rungCount);
      if (
        state.lastAvailableRungCount === rungCount &&
        state.sliderPosition === sliderPosition
      ) {
        return state;
      }

      return {
        ...state,
        lastAvailableRungCount: rungCount,
        sliderPosition,
      };
    }
  }
}

export function RebalancePage() {
  const [state, dispatch] = useReducer(
    rebalancePageReducer,
    undefined,
    loadRebalancePageState,
  );
  const rebalanceQuery = useRebalancePlan(state.committedAmount, state.rankBy);

  useEffect(() => {
    if (rebalanceQuery.data?.plan.status === "available") {
      dispatch({
        type: "planChanged",
        rungCount: rebalanceQuery.data.plan.rungs.length,
      });
    }
  }, [rebalanceQuery.data]);

  useEffect(() => {
    saveRebalancePageState(state);
  }, [state]);

  const viewModel = buildRebalancePageViewModel({
    amountInput: state.amountInput,
    committedAmount: state.committedAmount,
    response: rebalanceQuery.data,
    isFetching: rebalanceQuery.isFetching,
    isError: rebalanceQuery.isError,
    errorMessage: rebalanceQuery.error?.message ?? null,
    sliderPosition: state.sliderPosition,
  });

  const commitNow = () => {
    dispatch({
      type: "amountCommitted",
      amount: normalizeRebalanceAmount(state.amountInput),
    });
  };

  const sliderProgress =
    viewModel.slider && viewModel.slider.max > 1
      ? ((viewModel.slider.value - 1) / (viewModel.slider.max - 1)) * 100
      : 100;

  return (
    <section className="board-grid single">
      <article className="panel ledger-panel rebalance-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Portfolio</p>
            <h1>Rebalance preview</h1>
            <p className="form-hint">
              This only calculates a suggestion. No orders are placed and no
              transactions are saved.
            </p>
          </div>
          {viewModel.isRefreshing && viewModel.status === "available" ? (
            <span className="status-chip compact">Updating...</span>
          ) : null}
        </div>

        <div className="rebalance-controls">
          <div className="rebalance-amount">
            <div className="rebalance-amount-row">
              <label className="form-field rebalance-amount-field">
                <span>Amount (SEK)</span>
                <input
                  className="rebalance-amount-input"
                  type="text"
                  inputMode="decimal"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="10000.50 or -5000"
                  aria-describedby="rebalance-amount-hint"
                  value={state.amountInput}
                  onChange={(event) =>
                    dispatch({
                      type: "amountInputChanged",
                      amountInput: event.target.value,
                    })
                  }
                  onBlur={commitNow}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      commitNow();
                    }
                  }}
                />
              </label>
              <button
                type="button"
                className="button outline rebalance-update-button"
                onClick={commitNow}
              >
                Update preview
              </button>
            </div>
            <p id="rebalance-amount-hint" className="form-hint">
              A plus amount is money to invest. A minus amount is money to take
              out. With 0, the trades only move money between holdings.
            </p>
          </div>

          {viewModel.slider ? (
            <div className="rebalance-slider-block">
              <div className="rebalance-slider-header">
                <span className="conviction-field-label">Proposed trades</span>
                <div className="rebalance-slider-meta">
                  <span className="status-chip compact">
                    {viewModel.slider.tradeCountLabel}
                  </span>
                  {viewModel.slider.gapChangeLabel ? (
                    <span className="status-chip compact">
                      {viewModel.slider.gapChangeLabel}
                    </span>
                  ) : null}
                  <fieldset
                    className="segmented-control"
                    aria-label="Rebalance ranking"
                  >
                    <legend className="sr-only">Rebalance ranking</legend>
                    {rankByOptions.map((option) => (
                      <button
                        key={option.value}
                        type="button"
                        className={
                          state.rankBy === option.value ? "active" : undefined
                        }
                        aria-pressed={state.rankBy === option.value}
                        onClick={() =>
                          dispatch({
                            type: "rankByChanged",
                            rankBy: option.value,
                          })
                        }
                      >
                        {option.label}
                      </button>
                    ))}
                  </fieldset>
                </div>
              </div>
              <input
                className="rebalance-slider"
                type="range"
                min={1}
                max={viewModel.slider.max}
                step={1}
                value={viewModel.slider.value}
                aria-label="Rebalance trade count slider"
                style={
                  {
                    "--rebalance-slider-progress": `${sliderProgress}%`,
                  } as CSSProperties
                }
                onChange={(event) =>
                  dispatch({
                    type: "sliderChanged",
                    sliderPosition: Number(event.target.value),
                  })
                }
              />
            </div>
          ) : null}
        </div>

        {viewModel.warningBanner ? (
          <div className="rebalance-banner" role="alert">
            <span className="status-chip warning compact">
              {viewModel.warningBanner.label}
            </span>
            <p>{viewModel.warningBanner.message}</p>
          </div>
        ) : null}

        {viewModel.summary ? (
          <div className="summary-metrics rebalance-summary">
            <span>
              Requested{" "}
              <strong className="number">
                {viewModel.summary.requestedLabel}
              </strong>
            </span>
            <span>
              Projected net{" "}
              <strong className="number">
                {viewModel.summary.achievedNetLabel}
              </strong>
            </span>
            <span>
              Residual{" "}
              <strong className="number">
                {viewModel.summary.residualLabel}
              </strong>
            </span>
          </div>
        ) : null}

        {viewModel.status === "loading" ? (
          <div className="board-state">
            <div className="skeleton-bar" />
            <div className="skeleton-bar" />
            <div className="skeleton-bar" />
          </div>
        ) : null}

        {viewModel.status === "error" ? (
          <div className="board-state error">
            <p className="down">{viewModel.message}</p>
            <button
              type="button"
              className="button outline"
              onClick={() => void rebalanceQuery.refetch()}
            >
              Retry
            </button>
          </div>
        ) : null}

        {viewModel.status === "prompt" || viewModel.status === "unavailable" ? (
          <div className="board-state muted">
            <p>{viewModel.message}</p>
          </div>
        ) : null}

        {viewModel.status === "available" ? (
          <>
            {viewModel.tradeRows.length > 0 ? (
              <div className="table-wrap rebalance-table">
                <table aria-label="Proposed trades">
                  <thead>
                    <tr>
                      <th>Instrument</th>
                      <th>Side</th>
                      <th className="number-head">Shares</th>
                      <th className="number-head">Price (SEK)</th>
                      <th className="number-head">Amount (SEK)</th>
                      <th>Freshness</th>
                    </tr>
                  </thead>
                  <tbody>
                    {viewModel.tradeRows.map((row) => (
                      <tr
                        key={`${row.instrument.id}-${row.side}-${row.shares}`}
                      >
                        <td>
                          <div className="rebalance-instrument-cell">
                            <InstrumentCell
                              instrumentId={row.instrument.id}
                              name={row.instrument.name}
                              ticker={row.instrument.ticker}
                            />
                            {row.is_new ? (
                              <span className="status-chip compact rebalance-new-badge">
                                new
                              </span>
                            ) : null}
                          </div>
                        </td>
                        <td>
                          <span className="type-chip">{row.sideLabel}</span>
                        </td>
                        <td className="number">{row.sharesLabel}</td>
                        <td className="number">{row.priceBaseLabel}</td>
                        <td className="number">{row.amountBaseLabel}</td>
                        <td>{tradeFreshnessCell(row)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <div className="board-state muted rebalance-empty-state">
                <p>{viewModel.tradeRowsMessage}</p>
              </div>
            )}

            <div className="rebalance-balance">
              <div className="panel-header compact">
                <div>
                  <p className="eyebrow">Projected balance</p>
                  <h2>Gap vs plan target</h2>
                </div>
                <ul className="rebalance-legend" aria-label="Balance bars">
                  <li>
                    <span
                      className="rebalance-legend-swatch before"
                      aria-hidden="true"
                    />
                    Before
                  </li>
                  <li>
                    <span
                      className="rebalance-legend-swatch"
                      aria-hidden="true"
                    />
                    After
                  </li>
                </ul>
                {viewModel.balanceTotalLabel ? (
                  <span className="status-chip compact">
                    Total gap {viewModel.balanceTotalLabel}
                  </span>
                ) : null}
              </div>
              <div className="table-wrap">
                <table aria-label="Projected balance">
                  <thead>
                    <tr>
                      <th>Instrument</th>
                      <th>Action</th>
                      <th>Balance</th>
                      <th className="number-head">After gap</th>
                    </tr>
                  </thead>
                  <tbody>
                    {viewModel.balanceRows.map((row) => (
                      <tr key={row.instrument.id}>
                        <td>
                          <div className="rebalance-instrument-cell">
                            <InstrumentCell
                              instrumentId={row.instrument.id}
                              name={row.instrument.name}
                              ticker={row.instrument.ticker}
                            />
                            {row.is_new ? (
                              <span className="status-chip compact rebalance-new-badge">
                                new
                              </span>
                            ) : null}
                          </div>
                        </td>
                        <td>
                          {row.actionKind === "trade" ? (
                            <span className="type-chip">{row.actionLabel}</span>
                          ) : row.actionKind === "untraded" ? (
                            <span className="status-chip">
                              {row.actionLabel}
                            </span>
                          ) : (
                            <span>{row.actionLabel}</span>
                          )}
                        </td>
                        <td>{row.bar ? balanceBarCell(row.bar) : null}</td>
                        <td className="number">
                          {row.afterGapLabel}
                          {row.flipsSide ? (
                            <span className="status-chip warning compact rebalance-flip-chip">
                              Flips target band
                            </span>
                          ) : null}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          </>
        ) : null}
      </article>
    </section>
  );
}

function tradeFreshnessCell({
  freshnessLabel,
  freshnessTone,
  freshnessKind,
}: {
  freshnessLabel: string;
  freshnessTone: "warning" | "flat";
  freshnessKind: FreshnessKind;
}) {
  if (freshnessKind !== "fresh") {
    return <StaleSignal kind={freshnessKind} label={freshnessLabel} />;
  }

  return (
    <span
      className={
        freshnessTone === "warning"
          ? "status-chip warning compact"
          : "status-chip compact"
      }
      title={freshnessLabel}
    >
      {freshnessLabel}
    </span>
  );
}

function balanceBarCell(bar: RebalanceBalanceBarViewModel) {
  return (
    <div className="target-gap-track" title={bar.tooltip}>
      <span className="target-gap-axis" />
      {bar.before.side !== "on_target" ? (
        <span
          className={`target-gap-fill ghost ${bar.before.side}`}
          style={{ width: `${bar.before.widthPercent}%` }}
        />
      ) : null}
      {bar.after.side !== "on_target" ? (
        <span
          className={`target-gap-fill ${bar.after.side}`}
          style={{ width: `${bar.after.widthPercent}%` }}
        />
      ) : null}
    </div>
  );
}
