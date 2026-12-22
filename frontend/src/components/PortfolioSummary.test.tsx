// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { GainsRow, GainsSummary } from "../api/types";
import { PortfolioSummary } from "./PortfolioSummary";
import type { PriceRefreshStatus } from "./priceRefreshViewModel";

vi.mock("./useRefreshProgressLine", () => ({
  useRefreshProgressLine: () => null,
}));

const warning: PriceRefreshStatus["warning"] = {
  kind: "request_failed",
  label: "Refresh failed",
  detail: "Server unavailable",
};
const freshRows = [{ latest_price: { freshness: "fresh" } }] as GainsRow[];

afterEach(cleanup);

describe("PortfolioSummary price feedback", () => {
  it("shows warning and freshness together", () => {
    render(
      <PortfolioSummary
        summary={undefined}
        rows={freshRows}
        isCheckingPrices={false}
        refreshStatus={{ running: false, warning }}
      />,
    );
    expect(screen.getByText("Refresh failed")).toHaveAttribute(
      "title",
      "Server unavailable",
    );
    expect(screen.getByText("Fresh")).toBeTruthy();
    expect(screen.queryByText("Refreshing…")).toBeNull();
  });

  it("shows only Refreshing while running, then restores warning and freshness", () => {
    const { rerender } = render(
      <PortfolioSummary
        summary={undefined}
        rows={freshRows}
        isCheckingPrices={true}
        refreshStatus={{ running: true, warning }}
      />,
    );
    expect(screen.getByText("Refreshing…")).toBeTruthy();
    expect(screen.queryByText("Refresh failed")).toBeNull();
    expect(screen.queryByText("Fresh")).toBeNull();
    expect(screen.queryByText("Checking")).toBeNull();
    rerender(
      <PortfolioSummary
        summary={undefined}
        rows={freshRows}
        isCheckingPrices={false}
        refreshStatus={{ running: false, warning }}
      />,
    );
    expect(screen.getByText("Refresh failed")).toBeTruthy();
    expect(screen.getByText("Fresh")).toBeTruthy();
  });

  it.each([
    [true, "Checking"],
    [false, "No data"],
  ] as const)(
    "keeps warning alongside %s/%s when no freshness exists",
    (isCheckingPrices, label) => {
      render(
        <PortfolioSummary
          summary={undefined}
          rows={undefined}
          isCheckingPrices={isCheckingPrices}
          refreshStatus={{ running: false, warning }}
        />,
      );
      expect(screen.getByText("Refresh failed")).toBeTruthy();
      expect(screen.getByText(label)).toBeTruthy();
    },
  );
});

describe("PortfolioSummary total value", () => {
  function renderTotal(excluded_rows: number) {
    render(
      <MemoryRouter>
        <PortfolioSummary
          summary={
            {
              market_value_base: { status: "available", value: "1000.00" },
              excluded_rows,
            } as GainsSummary
          }
          rows={freshRows}
          isCheckingPrices={false}
          refreshStatus={{ running: false, warning: null }}
        />
      </MemoryRouter>,
    );
  }

  it("links to the holdings when some are not included", () => {
    renderTotal(2);
    expect(
      screen.getByRole("link", { name: "2 holdings not included" }),
    ).toHaveAttribute("href", "/holdings");
  });

  it("shows no notice for a complete total", () => {
    renderTotal(0);
    expect(screen.queryByRole("link")).toBeNull();
  });
});
