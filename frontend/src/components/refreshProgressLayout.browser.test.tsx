import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@testing-library/jest-dom/vitest";
import "../styles.css";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import type { GainsRow } from "../api/types";
import { AppBar } from "./AppBar";
import { appModeViewModel } from "./appModeViewModel";
import { PortfolioSummary } from "./PortfolioSummary";
import { usePriceRefresh } from "./usePriceRefresh";

const freshRows = [{ latest_price: { freshness: "fresh" } }] as GainsRow[];

const client = new QueryClient({
  defaultOptions: { queries: { retry: false } },
});

afterEach(() => {
  cleanup();
  client.clear();
  vi.unstubAllGlobals();
});

function Page() {
  const priceRefresh = usePriceRefresh();
  return (
    <>
      <AppBar
        appMode={appModeViewModel("development")}
        priceRefresh={priceRefresh}
      />
      <main className="workspace">
        <PortfolioSummary
          summary={undefined}
          rows={freshRows}
          isCheckingPrices={false}
          refreshStatus={priceRefresh.status}
        />
      </main>
    </>
  );
}

function box(element: Element) {
  const { left, top, width, height } = element.getBoundingClientRect();
  return { left, top, width, height };
}

it.each([1280, 1150, 1000, 901, 900, 375])(
  "moves nothing when refresh progress appears at %spx",
  async (width) => {
    await page.viewport(width, 900);
    let refreshing = false;
    vi.stubGlobal("fetch", (url: RequestInfo | URL) => {
      if (String(url) !== "/api/data-version") {
        throw new Error(`Unexpected request: ${url}`);
      }
      return Promise.resolve(
        Response.json({
          data_revision: "ledger-a:1",
          valuation_date: "2026-10-05",
          prices_refreshing: refreshing,
          refresh_progress: refreshing
            ? {
                stage: "step",
                steps: [
                  { id: "symbol_matching", label: "Matching price sources" },
                  { id: "prices", label: "Prices" },
                  { id: "exchange_rates", label: "Exchange rates" },
                  { id: "company_figures", label: "Company figures" },
                  { id: "price_history", label: "Price history" },
                  { id: "market_indexes", label: "Market indexes" },
                ],
                step_index: 3,
                part: {
                  id: "report_currency_rates",
                  label: "Report-currency rates",
                },
                done: 1234,
                total: 9876,
                prices_published: true,
              }
            : null,
        }),
      );
    });
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <Page />
        </MemoryRouter>
      </QueryClientProvider>,
    );

    await client.refetchQueries({ queryKey: ["data-version"] });
    await document.fonts.ready;
    await screen.findByText("Fresh");
    const fixed = [
      ...screen.getAllByRole("link"),
      screen.getByRole("button", { name: "Refresh prices" }),
      ...document.querySelectorAll(".metric-tile"),
    ];
    expect(fixed.length).toBeGreaterThan(8);
    const idle = fixed.map(box);

    refreshing = true;
    await client.invalidateQueries({ queryKey: ["data-version"] });
    const progress = await screen.findByRole("progressbar", {
      name: "Refresh progress",
    });
    const step = await screen.findByText("Step 4 of 6");
    await document.fonts.ready;

    expect(fixed.map(box)).toEqual(idle);
    const tile = progress.closest(".metric-tile");
    if (!tile) throw new Error("Progress is outside the Prices tile");
    for (const element of [progress, step]) {
      expect(element).toBeVisible();
      expect(element.getBoundingClientRect().right).toBeLessThanOrEqual(
        tile.getBoundingClientRect().right,
      );
    }
    expect(
      within(progress).getByText("Report-currency rates 1234 of 9876")
        .clientWidth,
    ).toBeGreaterThan(60);

    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      document.documentElement.clientWidth,
    );
  },
);
