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
import { AppBar } from "./AppBar";
import { appModeViewModel } from "./appModeViewModel";
import { usePriceRefresh } from "./usePriceRefresh";

const client = new QueryClient({
  defaultOptions: { queries: { retry: false } },
});

afterEach(() => {
  cleanup();
  client.clear();
  vi.unstubAllGlobals();
});

function Header() {
  const priceRefresh = usePriceRefresh();
  return (
    <AppBar
      appMode={appModeViewModel("development")}
      priceRefresh={priceRefresh}
    />
  );
}

function verticalCentre(bounds: DOMRect) {
  return bounds.top + bounds.height / 2;
}

it.each([1280, 1150, 1000, 901, 900, 375])(
  "keeps refresh progress on the navigation row without page overflow at %spx",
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
          <Header />
        </MemoryRouter>
      </QueryClientProvider>,
    );

    await client.refetchQueries({ queryKey: ["data-version"] });
    await document.fonts.ready;
    const header = screen.getByRole("banner");
    const actions = screen.getByRole("group", { name: "App actions" });
    const navigation = screen.getByRole("navigation", { name: "Primary" });
    const home = screen.getByRole("link", {
      name: "TickerTapeTallyBoard home",
    });
    const idleNavHeight = navigation.getBoundingClientRect().height;

    refreshing = true;
    await client.invalidateQueries({ queryKey: ["data-version"] });
    const progress = await screen.findByRole("progressbar", {
      name: "Refresh progress",
    });
    await document.fonts.ready;
    const actionsBounds = actions.getBoundingClientRect();
    const navBounds = navigation.getBoundingClientRect();
    const actionsCentre = verticalCentre(actionsBounds);
    const short = within(progress).getByText(
      "Report-currency rates 1234 of 9876",
    );
    const full = within(progress).getByText(
      "Step 4 of 6 · Prices updated · Report-currency rates 1234 of 9876",
    );

    if (width > 900) {
      const wordmark = within(home).getByText("TickerTapeTallyBoard");
      expect(wordmark.clientWidth).toBeGreaterThanOrEqual(wordmark.scrollWidth);
      expect(navBounds.height).toBe(idleNavHeight);
      const rightPadding = Number.parseFloat(
        getComputedStyle(header).paddingRight,
      );
      expect(
        Math.abs(actionsCentre - verticalCentre(navBounds)),
      ).toBeLessThanOrEqual(1);
      expect(
        Math.abs(
          header.getBoundingClientRect().right -
            rightPadding -
            actionsBounds.right,
        ),
      ).toBeLessThanOrEqual(1);
      // The group's column may be narrower than its content, so check the
      // button itself stays inside the header's content edge.
      const refreshButton = within(actions).getByRole("button", {
        name: "Refresh prices",
      });
      expect(refreshButton.getBoundingClientRect().right).toBeLessThanOrEqual(
        header.getBoundingClientRect().right - rightPadding + 1,
      );
      expect(full).toBeVisible();
      expect(short).not.toBeVisible();
    } else {
      expect(actionsCentre).toBeGreaterThanOrEqual(navBounds.top);
      expect(actionsCentre).toBeLessThanOrEqual(navBounds.bottom);
      expect(navBounds.top).toBeGreaterThan(
        home.getBoundingClientRect().bottom,
      );
      expect(short).toBeVisible();
      expect(full).not.toBeVisible();
    }

    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      document.documentElement.clientWidth,
    );
  },
);
