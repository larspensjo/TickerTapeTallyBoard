import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "../styles.css";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { page } from "vitest/browser";
import { periodBlock, periodTotals } from "../test/periodWaterfallFixtures";
import { GainsWaterfall } from "./GainsWaterfall";
import { periodWaterfallView } from "./waterfallViewModel";

afterEach(cleanup);

function textRects(element: HTMLElement): DOMRect[] {
  const range = document.createRange();
  range.selectNodeContents(element);
  return Array.from(range.getClientRects());
}

it("fits the percent heading and wraps the caption in a 420 px panel", async () => {
  await page.viewport(800, 900);
  const block = periodBlock();
  const view = periodWaterfallView(
    block,
    periodTotals(block),
    "modified_dietz",
    "annualised",
  );
  // Use fuller copy to exercise wrapping even when the default caption fits.
  const caption = `${view.caption} This percentage uses the return method selected on the Gains page for the holdings valued in this period.`;
  render(
    <main style={{ width: 420 }}>
      <GainsWaterfall
        view={view}
        title="Portfolio gains, year to date"
        className="panel dashboard-waterfall"
        percentHeading={view.percentHeading}
        caption={caption}
      />
    </main>,
  );
  await document.fonts.ready;

  const container = screen.getByRole("main");
  const panel = screen.getByRole("region", {
    name: "Portfolio gains, year to date",
  });
  const contents = within(panel);
  const heading = contents.getByText("% return");
  const headingBounds = heading.getBoundingClientRect();
  const headingText = textRects(heading);
  expect(new Set(headingText.map(({ top }) => top)).size).toBe(1);
  expect(heading.scrollWidth).toBeLessThanOrEqual(heading.clientWidth);
  for (const rect of headingText) {
    expect(rect.left).toBeGreaterThanOrEqual(headingBounds.left);
    expect(rect.right).toBeLessThanOrEqual(headingBounds.right);
  }

  const captionText = textRects(
    contents.getByText(/Modified Dietz, annualised/),
  );
  expect(new Set(captionText.map(({ top }) => top)).size).toBeGreaterThan(1);
  const panelBounds = panel.getBoundingClientRect();
  for (const rect of captionText) {
    expect(rect.left).toBeGreaterThanOrEqual(panelBounds.left);
    expect(rect.right).toBeLessThanOrEqual(panelBounds.right);
  }
  expect(container.clientWidth).toBe(420);
  expect(panel.scrollWidth).toBeLessThanOrEqual(panel.clientWidth);
  expect(container.scrollWidth).toBeLessThanOrEqual(container.clientWidth);
});

it("keeps the percent heading in lower case on a wide panel", async () => {
  await page.viewport(1400, 900);
  const block = periodBlock();
  const view = periodWaterfallView(
    block,
    periodTotals(block),
    "money_weighted",
    "absolute",
  );
  render(
    <main style={{ width: 700 }}>
      <GainsWaterfall
        view={view}
        title="Portfolio gains, all time"
        className="panel dashboard-waterfall"
        percentHeading={view.percentHeading}
        caption={view.caption}
      />
    </main>,
  );
  const panel = screen.getByRole("region", {
    name: "Portfolio gains, all time",
  });
  const heading = within(panel).getByText("% return");
  expect(getComputedStyle(heading).textTransform).toBe("none");
  expect(getComputedStyle(within(panel).getByText("SEK")).textTransform).toBe(
    "uppercase",
  );
});
