import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "../styles.css";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { page } from "vitest/browser";
import type { Figure } from "../api/types";
import { quarterValuation } from "../test/companyFiguresFixtures";
import {
  fundamentalsQuarterHistory,
  instrumentFundamentals,
} from "../test/instrumentFundamentalsFixture";
import { CompanyFiguresPanel } from "./CompanyFiguresPanel";

afterEach(cleanup);

function approximate(value: string): Figure {
  return {
    certainty: "approximate",
    value,
    reasons: [{ code: "figures_disagree" }],
  };
}

// The charts stack at 800px, so 801px exercises the tightest two-column grid.
it.each([801, 1280])(
  "keeps all nine ratios and their approximation markers on one line at %spx",
  async (width) => {
    await page.viewport(width, 900);
    const data = instrumentFundamentals();
    const threeDigit = approximate("123.4");
    const fourDigit = approximate("1234.5");
    const groupedText = width === 801 ? "~1.2K" : "~1,234.5";
    data.quarters = fundamentalsQuarterHistory(8).map((quarter, index) => ({
      ...quarter,
      valuation: quarterValuation(quarter.period_end, {
        pe: index % 2 === 0 ? threeDigit : fourDigit,
        ps: index % 2 === 0 ? threeDigit : fourDigit,
      }),
    }));
    data.latest_quarter_now = {
      period_end: "2026-09-30",
      ...quarterValuation("2026-11-06", { pe: threeDigit, ps: fourDigit }),
    };
    render(
      <div className="app-shell">
        <main className="workspace">
          <article className="asset-page">
            <CompanyFiguresPanel data={data} />
          </article>
        </main>
      </div>,
    );
    await document.fonts.ready;

    const sales = screen.getByRole("region", { name: "Sales" });
    const eps = screen.getByRole("region", { name: "EPS" });
    const salesBounds = sales.getBoundingClientRect();
    const epsBounds = eps.getBoundingClientRect();
    expect(salesBounds.top).toBe(epsBounds.top);
    expect(salesBounds.right).toBeLessThan(epsBounds.left);

    for (const { chart, ratioName, nowText } of [
      { chart: sales, ratioName: "P/S", nowText: groupedText },
      { chart: eps, ratioName: "P/E", nowText: "~123.4" },
    ]) {
      const bounds = chart.getBoundingClientRect();
      const scope = within(chart);
      expect(scope.getAllByRole("img")).toHaveLength(8);
      const historicalRatios = data.quarters.map((quarter, index) => {
        const ratio = scope.getByRole("figure", {
          name: `${ratioName} for the quarter ending ${quarter.period_end}`,
        });
        const ratioText = index % 2 === 0 ? "~123.4" : groupedText;
        return within(ratio).getByText(ratioText);
      });
      const now = scope.getByRole("figure", { name: "now" });
      const currentRatio = within(now).getByText(nowText);
      const caption = scope.getByText(`${ratioName} · quarter ×4`);
      let previousRight = bounds.left;
      for (const ratio of [...historicalRatios, currentRatio]) {
        const style = getComputedStyle(ratio);
        expect(style.display).not.toBe("none");
        expect(style.visibility).toBe("visible");
        const text = document.createRange();
        text.selectNodeContents(ratio);
        const lines = new Set(
          Array.from(text.getClientRects(), ({ top }) => top),
        );
        expect(lines.size).toBe(1);
        const box = text.getBoundingClientRect();
        expect(box.width).toBeGreaterThan(0);
        expect(box.height).toBeGreaterThan(0);
        expect(box.left).toBeGreaterThanOrEqual(previousRight);
        expect(box.right).toBeLessThanOrEqual(bounds.right);
        previousRight = box.right;
        expect(caption.getBoundingClientRect().top).toBeGreaterThanOrEqual(
          box.bottom,
        );
      }
      expect(chart.scrollWidth).toBeLessThanOrEqual(chart.clientWidth);
    }
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      document.documentElement.clientWidth,
    );
  },
);
