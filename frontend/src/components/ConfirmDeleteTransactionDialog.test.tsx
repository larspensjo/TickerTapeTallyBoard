// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, it } from "vitest";
import { ApiError } from "../api/client";
import type { Transaction } from "../api/types";
import { ConfirmDeleteTransactionDialog } from "./ConfirmDeleteTransactionDialog";

const transaction: Transaction = {
  id: 1,
  instrument_id: 1,
  type: "Buy",
  trade_date: "2026-01-02",
  quantity: 5,
  price: "12",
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

const dialogName = "Delete this transaction?";
const confirmName = "Delete transaction";
const message =
  "Another change to the ledger is still being saved. Try again in a moment.";

function OpenDeleteDialog() {
  const [open, setOpen] = useState(true);
  return open ? (
    <ConfirmDeleteTransactionDialog
      transaction={transaction}
      instrumentName="Synthetic Ledger Asset"
      onCancel={() => setOpen(false)}
      onConfirm={async () => {
        throw new ApiError("ledger_busy", message);
      }}
    />
  ) : null;
}

afterEach(cleanup);

it("a busy refusal keeps the dialog open and shows its message", async () => {
  render(<OpenDeleteDialog />);
  const dialog = screen.getByRole("dialog", { name: dialogName });
  await act(async () => {
    fireEvent.click(within(dialog).getByRole("button", { name: confirmName }));
  });

  const openDialog = screen.queryByRole("dialog", { name: dialogName });
  const alert = openDialog && within(openDialog).queryByRole("alert");
  const confirm =
    openDialog &&
    within(openDialog).queryByRole("button", { name: confirmName });
  expect(
    [alert?.textContent, Boolean(openDialog), confirm?.matches(":enabled")],
    "a busy refusal keeps the dialog open and shows its message",
  ).toEqual([message, true, true]);
});
