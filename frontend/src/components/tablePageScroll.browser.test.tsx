import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@testing-library/jest-dom/vitest";
import "../styles.css";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, waitFor } from "@testing-library/react";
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

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function instrument(id: number) {
  return {
    ...syntheticGain().instrument,
    id,
    name: `Synthetic Holding ${String(id).padStart(2, "0")}`,
  };
}

function holding(id: number): Holding {
  return {
    instrument: instrument(id),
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
      target_gap_base: money("100.00"),
      target_gap_percent: money("7.69"),
    },
    row_kind: "open",
    fundamentals: holdingsFundamentals(),
  } as Holding;
}

function stubApi(rowCount: number) {
  const ids = Array.from({ length: rowCount }, (_, index) => index + 1);
  vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
    const { pathname } = new URL(String(input), window.location.origin);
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
      "/api/gains": gainsResponse({
        data_revision: "1",
        rows: ids.map((id) => ({
          ...syntheticGain(),
          instrument: instrument(id),
        })),
      }),
      "/api/holdings": {
        data_revision: "1",
        holdings: ids.map(holding),
        hidden_watchlist_pool_count: 0,
      },
    };
    return Response.json(bodies[pathname] ?? { data_revision: "1" });
  });
}

async function openPage(path: string, rowCount: number) {
  stubApi(rowCount);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const { container } = render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  await waitFor(
    () =>
      expect(container.querySelectorAll(".table-wrap tbody tr")).toHaveLength(
        rowCount,
      ),
    { timeout: 10_000 },
  );
  await document.fonts.ready;
  const table = container.querySelector(".table-wrap");
  const footer = container.querySelector(".app-footer");
  if (!table || !footer) throw new Error("The page is incomplete");
  return { table, footer };
}

const pageScrolls = () =>
  document.documentElement.scrollHeight > window.innerHeight;
const scrollsDown = (element: Element) =>
  element.scrollHeight > element.clientHeight;

const paths = ["/holdings", "/gains"];

it.each(
  paths.flatMap((path) => [
    { path, width: 1290, height: 1210 },
    { path, width: 1290, height: 800 },
    { path, width: 1000, height: 900 },
  ]),
)(
  "$path fills a $width by $height window and scrolls only the table",
  async ({ path, width, height }) => {
    await page.viewport(width, height);
    const { table, footer } = await openPage(path, 40);

    expect(pageScrolls()).toBe(false);
    expect(scrollsDown(table)).toBe(true);
    expect(table.clientHeight).toBeGreaterThan(200);
    // The page ends at the bottom of the window: no unused space.
    expect(
      Math.abs(footer.getBoundingClientRect().bottom - height),
    ).toBeLessThan(2);
    const total = table.querySelector("tfoot");
    const last = total?.querySelector("th, td");
    if (!last) throw new Error("No total row");
    expect(last.getBoundingClientRect().bottom).toBeLessThanOrEqual(
      table.getBoundingClientRect().bottom + 1,
    );
  },
);

it.each(
  paths.flatMap((path) => [
    { path, width: 1290, height: 600 },
    { path, width: 700, height: 900 },
  ]),
)(
  "$path scrolls only the page in a small $width by $height window",
  async ({ path, width, height }) => {
    await page.viewport(width, height);
    const { table, footer } = await openPage(path, 40);

    expect(pageScrolls()).toBe(true);
    expect(scrollsDown(table)).toBe(false);
    // Nothing below the footer.
    expect(
      Math.abs(
        footer.getBoundingClientRect().bottom +
          window.scrollY -
          document.documentElement.scrollHeight,
      ),
    ).toBeLessThan(2);
  },
);

it.each(paths)("%s with few rows shows no scrollbar", async (path) => {
  await page.viewport(1290, 1210);
  const { table } = await openPage(path, 3);

  expect(pageScrolls()).toBe(false);
  expect(scrollsDown(table)).toBe(false);
});
