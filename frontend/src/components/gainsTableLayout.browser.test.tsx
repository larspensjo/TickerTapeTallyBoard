import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@fontsource/jetbrains-mono/latin-700.css";
import "@testing-library/jest-dom/vitest";
import "../styles.css";
import { cleanup, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, expect, it } from "vitest";
import { page } from "vitest/browser";
import type { GainsRow } from "../api/types";
import { gainsResponse, syntheticGain } from "../test/periodWaterfallFixtures";
import { GainsTable } from "./GainsTable";

afterEach(cleanup);

const large = { status: "available", value: "-1234567.89" } as const;
const percent = { status: "available", value: "-123.45" } as const;

function largeRow(id: number): GainsRow {
  const row = syntheticGain();
  return {
    ...row,
    instrument: { ...row.instrument, id, name: `Synthetic Holding ${id}` },
    cost_basis_base: large,
    market_value_base: large,
    total_return_base: large,
    total_return_percent: percent,
    capital_gain_base: large,
    income_base: large,
    currency_gain_base: large,
    day_change_base: large,
    day_change_percent: percent,
    reasons: id === 1 ? ["missing_price"] : [],
  };
}

it.each([1280, 1000, 375])(
  "keeps every digit of seven-figure amounts inside its cell at %spx",
  async (width) => {
    await page.viewport(width, 900);
    // Enough rows for a vertical scrollbar.
    const rows = Array.from({ length: 30 }, (_, index) => largeRow(index + 1));
    const { container } = render(
      <MemoryRouter>
        <main className="workspace">
          <article className="panel ledger-panel">
            <GainsTable
              rows={rows}
              totals={gainsResponse().totals}
              percentageMethod="money_weighted"
              filter=""
              onFilterChange={() => undefined}
              includeClosedPositions={false}
              onIncludeClosedPositionsChange={() => undefined}
              customRange={{ startDate: null, endDate: null }}
              selectedDatePreset="ytd"
              displayedPeriod={{
                preset: "ytd",
                startDate: "2026-01-01",
                endDate: "2026-12-22",
              }}
              isUpdating={false}
              onDatePresetChange={() => undefined}
              onDateRangeChange={() => undefined}
              valuationDate="2026-12-22"
              returnMethod="xirr"
              onReturnMethodChange={() => undefined}
            />
          </article>
        </main>
      </MemoryRouter>,
    );
    await document.fonts.ready;

    const amounts = container.querySelectorAll(
      ".gains-table td .number, .gains-table td strong",
    );
    expect(amounts.length).toBeGreaterThan(200);
    for (const amount of amounts) {
      const cell = amount.closest("td");
      if (!cell) throw new Error("Amount outside a cell");
      const text = document.createRange();
      text.selectNodeContents(amount);
      const inner = cell.getBoundingClientRect();
      const box = text.getBoundingClientRect();
      expect(box.left).toBeGreaterThanOrEqual(inner.left);
      expect(box.right).toBeLessThanOrEqual(inner.right);
    }

    const wrap = container.querySelector(".gains-table");
    if (!wrap) throw new Error("No table");
    if (width === 1280) {
      expect(wrap.scrollWidth).toBeLessThanOrEqual(wrap.clientWidth);
    }
  },
);
