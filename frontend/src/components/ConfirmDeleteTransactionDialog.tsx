import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import type { Transaction } from "../api/types";
import {
  FormattedNumber,
  formatGroupedNumber,
  formatUnitPrice,
} from "./valuationDisplay";

export function ConfirmDeleteTransactionDialog({
  transaction,
  instrumentName,
  onCancel,
  onConfirm,
}: {
  transaction: Transaction;
  instrumentName: string;
  onCancel: () => void;
  onConfirm: (id: number) => Promise<void>;
}) {
  const cancelButtonRef = useRef<HTMLButtonElement>(null);
  const confirmButtonRef = useRef<HTMLButtonElement>(null);
  const [pending, setPending] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const price = transaction.price ?? transaction.dividend_per_share;

  useEffect(() => {
    cancelButtonRef.current?.focus();
  }, []);

  function handleCancel() {
    if (!pending) onCancel();
  }

  // Escape cancels wherever focus is while the dialog is open, including
  // after a click on the dialog's text or backdrop moves focus to the page.
  useEffect(() => {
    function handleDocumentKeyDown(event: globalThis.KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      if (!pending) onCancel();
    }
    document.addEventListener("keydown", handleDocumentKeyDown);
    return () => document.removeEventListener("keydown", handleDocumentKeyDown);
  }, [pending, onCancel]);

  function handleKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Tab") {
      event.preventDefault();
      if (!pending && document.activeElement === cancelButtonRef.current) {
        confirmButtonRef.current?.focus();
      } else {
        cancelButtonRef.current?.focus();
      }
    }
  }

  async function handleConfirm() {
    if (pending) return;
    setPending(true);
    setErrorMessage(null);
    cancelButtonRef.current?.focus();
    try {
      await onConfirm(transaction.id);
    } catch (error) {
      setErrorMessage(
        error instanceof Error
          ? error.message
          : "Could not delete transaction.",
      );
      setPending(false);
    }
  }

  return (
    <div
      className="dialog-backdrop"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) {
          event.preventDefault();
          cancelButtonRef.current?.focus();
        }
      }}
    >
      <section
        className="panel dialog-panel"
        role="dialog"
        aria-modal="true"
        aria-labelledby="delete-transaction-title"
        onKeyDown={handleKeyDown}
      >
        <div className="panel-header">
          <h2 id="delete-transaction-title">Delete this transaction?</h2>
        </div>
        <div className="transaction-form dialog-form">
          <p>
            {instrumentName} · {transaction.type} · Quantity{" "}
            {formatGroupedNumber(transaction.quantity)} ·{" "}
            {transaction.trade_date}
          </p>
          {price ? (
            <p>
              {transaction.price ? "Price" : "Dividend per share"}{" "}
              <FormattedNumber
                value={formatUnitPrice(price)}
                prefix={transaction.currency ?? ""}
              />
            </p>
          ) : null}
          {errorMessage ? (
            <p className="form-error" role="alert">
              {errorMessage}
            </p>
          ) : null}
          <div className="form-actions">
            <button
              ref={cancelButtonRef}
              type="button"
              className="button outline"
              aria-disabled={pending}
              onClick={handleCancel}
            >
              Cancel
            </button>
            <button
              ref={confirmButtonRef}
              type="button"
              className="button outline danger"
              disabled={pending}
              onClick={() => void handleConfirm()}
            >
              Delete transaction
            </button>
          </div>
        </div>
      </section>
    </div>
  );
}
