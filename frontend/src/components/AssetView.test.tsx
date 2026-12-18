// @vitest-environment jsdom

import { cleanup, render, screen, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Instrument, PriceStatusInstrument } from "../api/types";
import { AssetView } from "./AssetView";

const useDeleteInstrument = vi.fn();
const useGains = vi.fn();
const useHoldings = vi.fn();
const useInstrumentFundamentals = vi.fn();
const useInstrumentPrices = vi.fn();
const useInstruments = vi.fn();
const usePriceStatus = vi.fn();
const useTransactions = vi.fn();
const useUpdateInstrumentConviction = vi.fn();
const useAppMode = vi.fn();

vi.mock("../api/queries", () => ({
  useDeleteInstrument: (...args: unknown[]) => useDeleteInstrument(...args),
  useGains: (...args: unknown[]) => useGains(...args),
  useHoldings: (...args: unknown[]) => useHoldings(...args),
  useInstrumentFundamentals: (...args: unknown[]) =>
    useInstrumentFundamentals(...args),
  useInstrumentPrices: (...args: unknown[]) => useInstrumentPrices(...args),
  useInstruments: (...args: unknown[]) => useInstruments(...args),
  usePriceStatus: (...args: unknown[]) => usePriceStatus(...args),
  useTransactions: (...args: unknown[]) => useTransactions(...args),
  useUpdateInstrumentConviction: (...args: unknown[]) =>
    useUpdateInstrumentConviction(...args),
}));

vi.mock("./useAppMode", () => ({
  useAppMode: (...args: unknown[]) => useAppMode(...args),
}));

const instrument: Instrument = {
  id: 1,
  symbol: "SUB",
  ticker: "SUB",
  exchange: "LSE",
  name: "Sub-unit listing",
  type: "Stock",
  currency: "GBP",
  conviction: "Other",
};

const priceStatus: PriceStatusInstrument = {
  instrument_id: 1,
  exchange: "LSE",
  symbol: "SUB",
  currency: "GBP",
  price_sources: [
    {
      provider: "YAHOO",
      provider_symbol: "SUB.L",
      asset_class: null,
      currency: "GBp",
      enabled: true,
    },
  ],
  effective_price_source: "YAHOO",
  open_quantity: 0,
  latest_price: {
    status: "missing",
    date: null,
    value: null,
    provider: null,
    provider_symbol: null,
    reason: "price_in_subunit_currency",
  },
  latest_fx: {
    status: "available",
    date: "2026-12-18",
    value: "1",
    provider: "identity",
    provider_symbol: null,
    reason: null,
  },
};

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("AssetView price source", () => {
  it.fails("the price-source chip says the price unit is unsupported", () => {
    const query = (data: unknown) => ({
      data,
      isPending: false,
      isError: false,
      refetch: vi.fn(),
    });
    useInstruments.mockReturnValue(query([instrument]));
    useGains.mockReturnValue(query({ rows: [] }));
    useHoldings.mockReturnValue(query({ holdings: [] }));
    useTransactions.mockReturnValue(query([]));
    usePriceStatus.mockReturnValue(
      query({
        refreshing: false,
        latest_run: null,
        instruments: [priceStatus],
      }),
    );
    useInstrumentPrices.mockReturnValue(query(undefined));
    useInstrumentFundamentals.mockReturnValue(query(undefined));
    useDeleteInstrument.mockReturnValue({
      isPending: false,
      isError: false,
      mutateAsync: vi.fn(),
      error: null,
    });
    useUpdateInstrumentConviction.mockReturnValue({ mutateAsync: vi.fn() });
    useAppMode.mockReturnValue({ canMutate: false });

    render(
      <MemoryRouter initialEntries={["/asset/1"]}>
        <Routes>
          <Route path="/asset/:id" element={<AssetView />} />
        </Routes>
      </MemoryRouter>,
    );

    const mappingPanel = screen.getByRole("region", {
      name: "Data and mapping",
    });
    expect(
      within(mappingPanel).getByText("Price unit unsupported"),
    ).toBeTruthy();
  });
});
