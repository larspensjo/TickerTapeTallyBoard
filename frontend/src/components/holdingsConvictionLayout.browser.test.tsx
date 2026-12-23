import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@testing-library/jest-dom/vitest";
import "../styles.css";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { App } from "../App";
import type { Holding } from "../api/types";
import { holdingsFundamentals } from "../test/companyFiguresFixtures";
import {
  gainsResponse,
  money,
  syntheticGain,
} from "../test/periodWaterfallFixtures";

const names = ["Birch Robotics", "Cedar Foods", "Maple Energy", "Willow Bank"];

function holding(name: string, index: number): Holding {
  return {
    instrument: {
      ...syntheticGain().instrument,
      id: index + 1,
      name,
      ticker: name.slice(0, 5).toUpperCase(),
      conviction: "Medium",
    },
    quantity: 10,
    cost_basis_native: "1000.00",
    average_cost_native: "100.00",
    base: {
      status: "available",
      cost_basis_base: "1000.00",
      average_cost_base: "100.00",
      fee_component_base: "0.00",
    },
    valuation: {
      market_value_base: money("1200.00"),
      unrealized_gain_base: money("200.00"),
      unrealized_gain_percent: money("20.00"),
      day_change_base: money("1.00"),
    },
    conviction_target: {
      conviction: "Medium",
      status: "below",
      target_value_base: money("1300.00"),
      target_gap_base: money("-100.00"),
      target_gap_percent: money("-7.69"),
    },
    row_kind: "open",
    fundamentals: holdingsFundamentals(),
  };
}

function stubApi() {
  const bodies: Record<string, unknown> = {
    "/api/data-version": {
      data_revision: "1",
      valuation_date: "2026-12-22",
      prices_refreshing: false,
      refresh_progress: null,
    },
    "/api/health": {
      status: "ok",
      version: "0.0.0",
      mode: "development",
      ledger: { mode: "memory", path: null },
      backup: {
        directory: "synthetic",
        last_snapshot_at: null,
        snapshot_count: 0,
        launch_status: "skipped",
        launch_error: null,
        listing_error: null,
      },
      build: { package: "synthetic", profile: "test" },
    },
    "/api/gains": gainsResponse({ data_revision: "1", rows: [] }),
    "/api/holdings": {
      data_revision: "1",
      holdings: names.map(holding),
      hidden_watchlist_pool_count: 0,
    },
  };
  vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
    const { pathname } = new URL(String(input), window.location.origin);
    return Response.json(bodies[pathname] ?? { data_revision: "1" });
  });
}

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
});

it.each([
  { width: 1280, height: 900 },
  { width: 375, height: 900 },
])(
  "fits the unsaved count and both buttons at $width px",
  async ({ width, height }) => {
    await page.viewport(width, height);
    stubApi();
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={["/holdings"]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await screen.findByRole("button", { name: "Save changes" });
    // Screen readers only announce a region that was there before the message.
    expect(
      screen
        .getAllByRole("status")
        .some((region) => region.matches(".toolbar-unsaved:empty")),
    ).toBe(true);
    for (const name of names.slice(0, 3)) {
      fireEvent.change(
        await screen.findByRole("combobox", { name: `Conviction for ${name}` }),
        { target: { value: "High" } },
      );
    }
    fireEvent.change(screen.getByPlaceholderText("Filter instrument"), {
      target: { value: "birch" },
    });
    const status = screen.getByText(
      "3 unsaved changes: 2 hidden by the filter",
    );
    await document.fonts.ready;

    const parts = [
      status,
      screen.getByRole("button", { name: "Discard 3 changes" }),
      screen.getByRole("button", { name: "Save 3 changes" }),
    ];
    const table = document
      .querySelector(".holdings-table")
      ?.getBoundingClientRect();
    for (const part of parts) {
      const box = part.getBoundingClientRect();
      expect(part).toBeVisible();
      expect(box.left).toBeGreaterThanOrEqual(0);
      expect(box.right).toBeLessThanOrEqual(width);
      expect(box.bottom).toBeLessThanOrEqual(table?.top ?? 0);
    }
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      document.documentElement.clientWidth,
    );
  },
);
