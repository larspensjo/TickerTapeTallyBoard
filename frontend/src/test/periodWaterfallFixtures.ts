import type {
  GainsResponse,
  GainsRow,
  GainsTotals,
  MoneyValue,
  PeriodWaterfall,
} from "../api/types";

export function money(value: string): MoneyValue {
  return { status: "available", value };
}

const zero = money("0.00");
export const valuationDate = "2026-09-12";
export const dataRevision = "synthetic:1";

export function periodBlock(
  overrides: Partial<PeriodWaterfall> = {},
): PeriodWaterfall {
  return {
    start_value_base: money("100.00"),
    bought_base: money("50.00"),
    price_effect_base: money("28.00"),
    fx_effect_base: money("-7.00"),
    income_base: money("11.00"),
    brokerage_base: money("3.00"),
    taken_out_base: money("41.00"),
    end_value_base: money("138.00"),
    total_return_base: money("29.00"),
    excluded_rows: 0,
    ...overrides,
  };
}

export function unavailablePeriodBlock(): PeriodWaterfall {
  const unavailable: MoneyValue = {
    status: "unavailable",
    reasons: ["missing_price"],
  };
  return {
    start_value_base: unavailable,
    bought_base: unavailable,
    price_effect_base: unavailable,
    fx_effect_base: unavailable,
    income_base: unavailable,
    brokerage_base: unavailable,
    taken_out_base: unavailable,
    end_value_base: unavailable,
    total_return_base: unavailable,
    excluded_rows: 2,
  };
}

export function periodTotals(
  block: PeriodWaterfall,
  percent: MoneyValue = block.total_return_base.status === "available"
    ? money("12.34")
    : block.total_return_base,
): GainsTotals {
  const capitalGain =
    block.price_effect_base.status === "available" &&
    block.brokerage_base.status === "available"
      ? money(
          (
            Number(block.price_effect_base.value) -
            Number(block.brokerage_base.value)
          ).toFixed(2),
        )
      : block.total_return_base;
  return {
    capital_gain_base: capitalGain,
    capital_gain_percent: zero,
    income_base: block.income_base,
    income_percent: zero,
    currency_gain_base: block.fx_effect_base,
    currency_gain_percent: zero,
    total_return_base: block.total_return_base,
    total_return_percent: percent,
    excluded_rows: block.excluded_rows,
  };
}

export function syntheticGain(): GainsRow {
  return {
    instrument: {
      id: 1,
      symbol: "SYNTHA",
      ticker: "SYNTHA",
      exchange: "XSTO",
      name: "Synthetic Holding A",
      type: "Stock",
      currency: "SEK",
      conviction: "Other",
    },
    quantity: 1,
    cost_basis_native: "100.00",
    cost_basis_base: money("100.00"),
    performance_start_date: null,
    performance_denominator_base: money("100.00"),
    capital_gain_base: money("20.00"),
    capital_gain_percent: money("20.00"),
    income_base: zero,
    currency_gain_base: zero,
    currency_gain_percent: zero,
    total_return_base: money("20.00"),
    total_return_percent: money("20.00"),
    latest_price: null,
    previous_price: null,
    latest_fx: null,
    previous_fx: null,
    market_value_native: money("120.00"),
    market_value_base: money("120.00"),
    proceeds_native: zero,
    proceeds_base: zero,
    unrealized_gain_base: money("20.00"),
    unrealized_gain_percent: money("20.00"),
    realized_gain_base: zero,
    realized_cost_basis_base: zero,
    price_effect_base: money("20.00"),
    fx_effect_base: zero,
    day_change_base: zero,
    day_change_percent: zero,
    reasons: [],
    position_status: "open",
  };
}

export function gainsResponse(
  overrides: Partial<GainsResponse> = {},
  block = periodBlock(),
): GainsResponse {
  const oldTotal =
    block.total_return_base.status === "available"
      ? money("20.00")
      : block.total_return_base;
  return {
    data_revision: dataRevision,
    as_of_date: valuationDate,
    base_currency: "SEK",
    include_closed_positions: false,
    summary: {
      market_value_base: money("120.00"),
      cost_basis_base: money("100.00"),
      unrealized_gain_base: money("20.00"),
      unrealized_gain_percent: money("20.00"),
      price_effect_base: money("20.00"),
      fx_effect_base: zero,
      day_change_base: zero,
      day_change_percent: zero,
      excluded_rows: 0,
    },
    totals: periodTotals(block),
    rows: [],
    period_waterfall: block,
    portfolio_waterfall: {
      cost_basis_base: money("100.00"),
      held_fee_component_base: zero,
      price_effect_base: money("20.00"),
      fx_effect_base: zero,
      market_value_base: money("120.00"),
      realized_gain_base: zero,
      realized_fee_base: zero,
      realized_cost_basis_base: zero,
      brokerage_total_base: zero,
      income_base: zero,
      unrealized_gain_base: money("20.00"),
      total_return_base: oldTotal,
      income_not_tracked: false,
      excluded_rows: 0,
    },
    report_period: { start_date: "2026-01-01", end_date: valuationDate },
    percentage_method: "money_weighted",
    display_percent_kind: "absolute",
    ...overrides,
  };
}
