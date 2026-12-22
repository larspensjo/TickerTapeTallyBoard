import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@testing-library/jest-dom/vitest";
import "../styles.css";
import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, expect, it } from "vitest";
import { page } from "vitest/browser";
import type { GainsRow, GainsSummary } from "../api/types";
import { PortfolioSummary } from "./PortfolioSummary";

afterEach(cleanup);

const amount = (value: string) => ({ status: "available", value });
const rows = [{ latest_price: { freshness: "fresh" } }] as GainsRow[];

function summary(excluded_rows: number) {
  return {
    market_value_base: amount("1234567.89"),
    day_change_base: amount("-1234.56"),
    day_change_percent: amount("-0.10"),
    unrealized_gain_base: amount("123456.78"),
    unrealized_gain_percent: amount("10.00"),
    excluded_rows,
  } as GainsSummary;
}

function Band({ excluded }: { excluded: number }) {
  return (
    <MemoryRouter>
      <main className="workspace">
        <PortfolioSummary
          summary={summary(excluded)}
          rows={rows}
          isCheckingPrices={false}
          refreshStatus={{ running: false, warning: null }}
        />
      </main>
    </MemoryRouter>
  );
}

it.each([1280, 1150, 1000, 901, 900, 375])(
  "fits the left-out holdings notice in the Total value tile at %spx",
  async (width) => {
    await page.viewport(width, 900);
    const { rerender } = render(<Band excluded={0} />);
    await document.fonts.ready;
    const band = screen.getByRole("region", { name: "Portfolio summary" });
    const completeHeight = band.getBoundingClientRect().height;

    rerender(<Band excluded={12} />);
    const notice = screen.getByRole("link", {
      name: "12 holdings not included",
    });
    await document.fonts.ready;
    const tile = notice.closest(".metric-tile");
    if (!tile) throw new Error("The notice is outside a tile");
    const inner = tile.getBoundingClientRect();
    const box = notice.getBoundingClientRect();

    expect(notice).toBeVisible();
    expect(box.left).toBeGreaterThanOrEqual(inner.left);
    expect(box.right).toBeLessThanOrEqual(inner.right);
    expect(box.bottom).toBeLessThanOrEqual(inner.bottom);
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      document.documentElement.clientWidth,
    );
    if (width >= 1000) {
      expect(band.getBoundingClientRect().height).toBe(completeHeight);
    }
  },
);
