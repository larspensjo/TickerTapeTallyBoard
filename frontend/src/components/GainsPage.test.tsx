// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { gainsResponse, syntheticGain } from "../test/periodWaterfallFixtures";
import { GainsPage } from "./GainsPage";

const useGains = vi.fn();
const useAppMode = vi.fn();

vi.mock("../api/queries", () => ({
  useGains: (...args: unknown[]) => useGains(...args),
}));

vi.mock("./useAppMode", () => ({
  useAppMode: (...args: unknown[]) => useAppMode(...args),
}));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("GainsPage empty state", () => {
  it.each([true, false])(
    "offers ledger entry and price refresh only when mutable (%s)",
    (canMutate) => {
      useAppMode.mockReturnValue({ canMutate });
      useGains.mockReturnValue({
        data: { rows: [] },
        isPending: false,
        isError: false,
        refetch: vi.fn(),
      });

      render(
        <MemoryRouter>
          <GainsPage
            selectedDatePreset="all"
            customRange={{ startDate: null, endDate: null }}
            valuationDate="2026-09-12"
            onDatePresetChange={vi.fn()}
            onDateRangeChange={vi.fn()}
          />
        </MemoryRouter>,
      );

      expect(screen.getByText(/No valued holdings yet\./)).toBeTruthy();
      if (canMutate) {
        expect(
          screen.getByRole("link", { name: "Transactions page" }),
        ).toHaveAttribute("href", "/transactions");
        expect(
          screen.getByRole("link", {
            name: "import from Avanza or Sharesight",
          }),
        ).toHaveAttribute("href", "/import");
        expect(screen.getByText(/Then refresh prices\./)).toBeTruthy();
      } else {
        expect(screen.getByText("No valued holdings yet.")).toBeTruthy();
        expect(screen.queryByRole("link")).toBeNull();
        expect(screen.queryByText(/Then refresh prices/)).toBeNull();
      }
    },
  );
});

it("changing the method on Gains is saved in the stored format", () => {
  const key = "gains.returnMethod";
  localStorage.removeItem(key);
  useAppMode.mockReturnValue({ canMutate: true });
  useGains.mockReturnValue({
    data: gainsResponse({ rows: [syntheticGain()] }),
    isPending: false,
    isError: false,
  });

  try {
    render(
      <MemoryRouter>
        <GainsPage
          selectedDatePreset="ytd"
          customRange={{ startDate: null, endDate: null }}
          valuationDate="2026-09-12"
          onDatePresetChange={vi.fn()}
          onDateRangeChange={vi.fn()}
        />
      </MemoryRouter>,
    );

    const method = screen.getByRole("combobox", { name: "Return method" });
    const simple = within(method).getByRole<HTMLOptionElement>("option", {
      name: "Simple",
    });
    fireEvent.change(method, { target: { value: simple.value } });
    expect(localStorage.getItem(key)).toBe("simple");
  } finally {
    localStorage.removeItem(key);
  }
});

describe("GainsPage scope", () => {
  function renderYtd(isPlaceholderData: boolean) {
    useAppMode.mockReturnValue({ canMutate: true });
    useGains.mockReturnValue({
      data: gainsResponse({ rows: [syntheticGain()] }),
      isPending: false,
      isError: false,
      isPlaceholderData,
    });
    render(
      <MemoryRouter>
        <GainsPage
          selectedDatePreset="ytd"
          customRange={{ startDate: null, endDate: null }}
          valuationDate={null}
          onDatePresetChange={vi.fn()}
          onDateRangeChange={vi.fn()}
        />
      </MemoryRouter>,
    );
  }

  it("names the period above the totals and on the income column", () => {
    renderYtd(false);
    expect(
      screen.getByRole("heading", { name: "Portfolio gains, year to date" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("columnheader", { name: /Income\s*year to date/ }),
    ).toBeTruthy();
    expect(
      screen.getByText(/^Each holding: gains since purchase/),
    ).toBeTruthy();
    expect(screen.queryByText("Updating")).toBeNull();
  });

  it("says it is updating and names no period while old figures are shown", () => {
    renderYtd(true);
    expect(screen.getByRole("status")).toHaveTextContent("Updating");
    expect(
      screen.getByRole("heading", { name: "Portfolio gains" }),
    ).toBeTruthy();
    expect(screen.queryByText(/year to date/)).toBeNull();
  });
});
