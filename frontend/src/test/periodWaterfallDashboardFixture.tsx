import { type QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useState } from "react";
import { MemoryRouter } from "react-router-dom";
import { vi } from "vitest";
import type { DateRange, GainsPeriod, GainsResponse } from "../api/types";
import { Dashboard } from "../components/Dashboard";
import {
  dataRevision,
  gainsResponse,
  valuationDate,
} from "./periodWaterfallFixtures";

function DashboardWithDateSelection({
  preset = "ytd",
  customRange = { startDate: null, endDate: null },
}: {
  preset?: GainsPeriod;
  customRange?: DateRange;
}) {
  const [selected, setSelected] = useState(preset);
  const [range, setRange] = useState(customRange);
  return (
    <Dashboard
      selectedDatePreset={selected}
      customRange={range}
      valuationDate={valuationDate}
      onDatePresetChange={setSelected}
      onDateRangeChange={setRange}
    />
  );
}

export function periodDashboard(
  client: QueryClient,
  preset?: GainsPeriod,
  customRange?: DateRange,
) {
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <DashboardWithDateSelection preset={preset} customRange={customRange} />
      </MemoryRouter>
    </QueryClientProvider>
  );
}

export function stubFetch(
  gains: (url: URL) => GainsResponse | Promise<GainsResponse> = () =>
    gainsResponse(),
) {
  const gainsRequests: URL[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string) => {
      const url = new URL(path, "http://localhost");
      switch (url.pathname) {
        case "/api/gains":
          gainsRequests.push(url);
          return Response.json(await gains(url));
        case "/api/data-version":
          return Response.json({
            data_revision: dataRevision,
            valuation_date: valuationDate,
            prices_refreshing: false,
            refresh_progress: null,
          });
        case "/api/portfolio/value-history":
          return Response.json({
            data_revision: dataRevision,
            base_currency: "SEK",
            start_date: "2025-01-01",
            points: [],
          });
        case "/api/health":
          return Response.json({ mode: "demo" });
        default:
          throw new Error(`Unexpected request ${path}`);
      }
    }),
  );
  return gainsRequests;
}

export function matchesMoneyMovedSummary(
  _text: string,
  element: Element | null,
): boolean {
  const summary =
    /^Value at start.*Bought.*Taken out \(sales, dividends\).*Value at end/s;
  const matches = (node: Element) => {
    const text = node.textContent?.trim() ?? "";
    return summary.test(text) && !text.includes("Total return");
  };
  return (
    !!element && matches(element) && !Array.from(element.children).some(matches)
  );
}
