import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@testing-library/jest-dom/vitest";
import "../styles.css";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { RebalancePage } from "./RebalancePage";

const instrument = {
  id: 1,
  symbol: "AAA",
  ticker: "AAA",
  name: "Alpha",
  exchange: "STO",
  type: "Stock",
  currency: "SEK",
  conviction: "Low",
};

const plan = {
  data_revision: "test",
  amount_base: "0.00",
  base_currency: "SEK",
  plan: {
    status: "available",
    pool_value_base: "700000.00",
    candidate_count: 1,
    rungs: [
      {
        selected_count: 1,
        effective_trade_count: 1,
        trades: [
          {
            instrument,
            side: "buy",
            shares: 12,
            price_base: "512.30",
            amount_base: "6147.60",
            freshness: "fresh",
            is_new: false,
          },
        ],
        untraded: [],
        balance: [
          {
            instrument,
            gap_before_base: "-7000.00",
            gap_after_base: "-852.40",
            gap_before_percent: "-40.00",
            gap_after_percent: "-5.00",
            status_before: "below",
            status_after: "below",
            is_new: false,
          },
        ],
        achieved_net_base: "6147.60",
        residual_base: "-6147.60",
        coverage_percent: "87.82",
        total_gap_before_base: "7000.00",
        total_gap_after_base: "852.40",
      },
    ],
  },
};

beforeEach(() => {
  localStorage.clear();
  vi.spyOn(globalThis, "fetch").mockImplementation(async () =>
    Response.json(plan),
  );
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it.each([1280, 900, 375])(
  "keeps the amount and its button on one row at %spx",
  async (width) => {
    await page.viewport(width, 900);
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <main className="workspace">
            <RebalancePage />
          </main>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await screen.findByRole("list", { name: "Balance bars" });
    await document.fonts.ready;

    const input = screen
      .getByRole("textbox", { name: "Amount (SEK)" })
      .getBoundingClientRect();
    const button = screen
      .getByRole("button", { name: "Update preview" })
      .getBoundingClientRect();
    const hint = screen.getByText(/minus amount/i).getBoundingClientRect();

    expect(button.left).toBeGreaterThanOrEqual(input.right);
    expect(button.left - input.right).toBeLessThanOrEqual(16);
    expect(Math.abs(button.bottom - input.bottom)).toBeLessThanOrEqual(1);
    expect(hint.top).toBeGreaterThanOrEqual(input.bottom);
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      document.documentElement.clientWidth,
    );
  },
);
