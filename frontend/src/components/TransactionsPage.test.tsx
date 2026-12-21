// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Instrument, Transaction } from "../api/types";
import { TransactionsPage } from "./TransactionsPage";

const useDeleteTransaction = vi.fn();
const useInstruments = vi.fn();
const useTransactions = vi.fn();
const useCreateTransaction = vi.fn();
const useUpsertInstrument = vi.fn();
const useAppMode = vi.fn();

vi.mock("../api/queries", () => ({
  useDataVersion: (
    select?: (version: { valuation_date: string }) => unknown,
  ) => {
    const version = { valuation_date: "2026-10-04" };
    return { data: select ? select(version) : version };
  },
  useDeleteTransaction: (...args: unknown[]) => useDeleteTransaction(...args),
  useInstruments: (...args: unknown[]) => useInstruments(...args),
  useTransactions: (...args: unknown[]) => useTransactions(...args),
  useCreateTransaction: (...args: unknown[]) => useCreateTransaction(...args),
  useUpsertInstrument: (...args: unknown[]) => useUpsertInstrument(...args),
}));

vi.mock("./useAppMode", () => ({
  useAppMode: (...args: unknown[]) => useAppMode(...args),
}));

function setupQueries() {
  useDeleteTransaction.mockReturnValue({
    mutateAsync: vi.fn(),
    isPending: false,
    variables: null,
  });
  useInstruments.mockReturnValue({ data: [] });
  useTransactions.mockReturnValue({
    data: [],
    isPending: false,
    isError: false,
    refetch: vi.fn(),
  });
  useCreateTransaction.mockReturnValue({ mutateAsync: vi.fn() });
  useUpsertInstrument.mockReturnValue({ mutateAsync: vi.fn() });
}

const instrument: Instrument = {
  id: 1,
  name: "Evolution",
  symbol: "EVO",
  ticker: "EVO",
  exchange: "STO",
  type: "Stock",
  currency: "SEK",
  conviction: "Other",
};

const transaction: Transaction = {
  id: 42,
  instrument_id: instrument.id,
  type: "Buy",
  trade_date: "2026-09-12",
  quantity: 3,
  price: "100.00",
  dividend_per_share: null,
  currency: "SEK",
  fx_rate_to_base: null,
  brokerage: null,
  brokerage_currency: null,
  source_value: null,
  source_currency: null,
  note: null,
  import_batch_id: null,
};

function renderTransactionsPage(canMutate: boolean, withTransaction = false) {
  setupQueries();
  useAppMode.mockReturnValue({ canMutate });
  if (withTransaction) {
    useInstruments.mockReturnValue({ data: [instrument] });
    useTransactions.mockReturnValue({
      data: [transaction],
      isPending: false,
      isError: false,
      refetch: vi.fn(),
    });
  }

  render(
    <MemoryRouter>
      <TransactionsPage />
    </MemoryRouter>,
  );
}

function renderWithTransaction() {
  renderTransactionsPage(true, true);
  return {
    deleteButton: screen.getByRole("button", {
      name: "Delete Evolution Buy 2026-09-12…",
    }),
    mutateAsync: useDeleteTransaction.mock.results[0].value.mutateAsync,
  };
}

function deleteDialog() {
  return screen.getByRole("dialog", { name: "Delete this transaction?" });
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("TransactionsPage", () => {
  it("first delete click does not delete", () => {
    const { deleteButton, mutateAsync } = renderWithTransaction();

    fireEvent.click(deleteButton);

    expect(mutateAsync).not.toHaveBeenCalled();
    const dialog = within(deleteDialog());
    expect(dialog.getByRole("button", { name: "Cancel" })).toHaveFocus();
    expect(
      dialog.getByText(/Evolution.*Buy.*Quantity 3.*2026-09-12/),
    ).toBeTruthy();
    expect(dialog.getByText("SEK")).toBeTruthy();
  });

  it("cancels transaction deletion and returns focus to the row", () => {
    const { deleteButton, mutateAsync } = renderWithTransaction();
    fireEvent.click(deleteButton);

    fireEvent.click(
      within(deleteDialog()).getByRole("button", { name: "Cancel" }),
    );

    expect(mutateAsync).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(deleteButton).toHaveFocus();
  });

  it("cancels transaction deletion with Escape and returns focus to the row", () => {
    const { deleteButton, mutateAsync } = renderWithTransaction();
    fireEvent.click(deleteButton);
    const cancel = within(deleteDialog()).getByRole("button", {
      name: "Cancel",
    });

    fireEvent.keyDown(cancel, { key: "Escape" });

    expect(mutateAsync).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(deleteButton).toHaveFocus();
  });

  it("cancels with Escape after focus has left the dialog without deleting", () => {
    const { deleteButton, mutateAsync } = renderWithTransaction();
    fireEvent.click(deleteButton);
    expect(
      mutateAsync,
      "Opening confirmation should leave the transaction in place",
    ).not.toHaveBeenCalled();

    const dialog = deleteDialog();
    // A click on the dialog's text or backdrop moves focus to the page body.
    within(dialog).getByRole("button", { name: "Cancel" }).blur();
    expect(document.body).toHaveFocus();
    fireEvent.keyDown(document.body, { key: "Escape" });

    expect(
      screen.queryByRole("dialog", { name: "Delete this transaction?" }),
      "Escape should dismiss the dialog after focus has left it",
    ).toBeNull();
    expect(mutateAsync).not.toHaveBeenCalled();
    expect(deleteButton).toHaveFocus();
  });

  it("deletes the confirmed transaction once and closes the dialog", async () => {
    const { deleteButton, mutateAsync } = renderWithTransaction();
    mutateAsync.mockResolvedValue(undefined);
    fireEvent.click(deleteButton);
    const confirm = within(deleteDialog()).getByRole("button", {
      name: "Delete transaction",
    });

    fireEvent.click(confirm);
    expect(confirm).toBeDisabled();
    fireEvent.click(confirm);

    expect(mutateAsync).toHaveBeenCalledExactlyOnceWith(transaction.id);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("shows a rejected deletion inside the dialog and keeps the row", async () => {
    const { deleteButton, mutateAsync } = renderWithTransaction();
    mutateAsync.mockRejectedValue(
      new Error("A later sale depends on this buy."),
    );
    fireEvent.click(deleteButton);
    const dialog = within(deleteDialog());
    const confirm = dialog.getByRole("button", { name: "Delete transaction" });

    fireEvent.click(confirm);

    expect(await dialog.findByRole("alert")).toHaveTextContent(
      "A later sale depends on this buy.",
    );
    expect(confirm).toBeEnabled();
    expect(deleteButton).toBeInTheDocument();
  });

  it("returns focus to the add transaction button after Cancel", () => {
    renderTransactionsPage(true);

    const toggle = screen.getByRole("button", { name: "Add transaction" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(toggle);

    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(
      screen.getByRole("region", { name: "Add transaction" }),
    ).toBeTruthy();

    const cancel = screen.getByRole("button", { name: "Cancel" });
    cancel.focus();
    fireEvent.click(cancel);

    expect(
      screen.queryByRole("region", { name: "Add transaction" }),
    ).toBeNull();
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).toHaveFocus();
  });

  it("closes the form when the header add transaction button is clicked again", () => {
    renderTransactionsPage(true);

    const toggle = screen.getByRole("button", { name: "Add transaction" });
    fireEvent.click(toggle);

    expect(
      screen.getByRole("region", { name: "Add transaction" }),
    ).toBeTruthy();
    expect(toggle).toHaveAttribute("aria-expanded", "true");

    fireEvent.click(toggle);

    expect(
      screen.queryByRole("region", { name: "Add transaction" }),
    ).toBeNull();
    expect(toggle).toHaveAttribute("aria-expanded", "false");
  });

  it("returns focus to the add transaction button after Save", async () => {
    renderTransactionsPage(true);
    useUpsertInstrument.mockReturnValue({
      mutateAsync: vi.fn().mockResolvedValue({ instrument: { id: 1 } }),
    });
    useCreateTransaction.mockReturnValue({
      mutateAsync: vi.fn().mockResolvedValue({}),
    });

    const toggle = screen.getByRole("button", { name: "Add transaction" });
    fireEvent.click(toggle);
    fireEvent.change(screen.getByRole("textbox", { name: "Symbol" }), {
      target: { value: "TEST" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "Exchange" }), {
      target: { value: "TEST" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "Name" }), {
      target: { value: "Test instrument" },
    });
    fireEvent.change(screen.getByRole("spinbutton", { name: "Quantity" }), {
      target: { value: "1" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "Price (native)" }), {
      target: { value: "10" },
    });

    const save = screen.getByRole("button", { name: "Save transaction" });
    save.focus();
    fireEvent.click(save);

    await waitFor(() => {
      expect(
        screen.queryByRole("region", { name: "Add transaction" }),
      ).toBeNull();
    });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).toHaveFocus();
  });

  it("shows the add transaction invitation in the mutable empty state", () => {
    renderTransactionsPage(true);

    expect(screen.getByText(/Use Add transaction above/)).toBeTruthy();
    expect(screen.getByText(/No transactions yet\./)).toBeTruthy();
    expect(
      screen.getByRole("link", { name: "import from Avanza or Sharesight" }),
    ).toHaveAttribute("href", "/import");
  });

  it("omits the add action and invitation in demo mode", () => {
    renderTransactionsPage(false);

    expect(
      screen.queryByRole("button", { name: "Add transaction" }),
    ).toBeNull();
    expect(screen.getByText("No transactions yet.")).toBeTruthy();
    expect(screen.queryByText(/Use Add transaction above/)).toBeNull();
    expect(
      screen.queryByRole("link", { name: "import from Avanza or Sharesight" }),
    ).toBeNull();
  });
});
