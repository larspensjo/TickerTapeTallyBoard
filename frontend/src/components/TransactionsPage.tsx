import { Plus } from "lucide-react";
import { useCallback, useRef, useState } from "react";
import { selectValuationDate } from "../api/dataVersion";
import {
  useDataVersion,
  useDeleteTransaction,
  useInstruments,
  useTransactions,
} from "../api/queries";
import type { Transaction } from "../api/types";
import { AddTransactionForm } from "./AddTransactionForm";
import { AsyncBoundary } from "./AsyncBoundary";
import { ConfirmDeleteTransactionDialog } from "./ConfirmDeleteTransactionDialog";
import { LedgerEntryInvitation } from "./LedgerEntryInvitation";
import { TransactionsTable } from "./TransactionsTable";
import { useAppMode } from "./useAppMode";

export function TransactionsPage() {
  const [filter, setFilter] = useState("");
  const [formOpen, setFormOpen] = useState(false);
  const addTransactionButtonRef = useRef<HTMLButtonElement>(null);
  const [deleteTarget, setDeleteTarget] = useState<{
    transaction: Transaction;
    instrumentName: string;
  } | null>(null);
  const deleteButtonRef = useRef<HTMLButtonElement>(null);
  const appMode = useAppMode();
  const instrumentsQuery = useInstruments();
  const { data: valuationDate } = useDataVersion(selectValuationDate);
  const transactionsQuery = useTransactions();
  const deleteTransaction = useDeleteTransaction();
  const handleRequestDelete = useCallback(
    (
      transaction: Transaction,
      instrumentName: string,
      trigger: HTMLButtonElement,
    ) => {
      deleteButtonRef.current = trigger;
      setDeleteTarget({ transaction, instrumentName });
    },
    [],
  );

  function handleCloseForm() {
    setFormOpen(false);
    addTransactionButtonRef.current?.focus();
  }

  function handleCancelDelete() {
    setDeleteTarget(null);
    deleteButtonRef.current?.focus();
    deleteButtonRef.current = null;
  }

  async function handleDelete(id: number) {
    await deleteTransaction.mutateAsync(id);
    setDeleteTarget(null);
    deleteButtonRef.current = null;
    addTransactionButtonRef.current?.focus();
  }

  return (
    <section className="board-grid single">
      <article className="panel ledger-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Portfolio</p>
            <h1>Transactions</h1>
          </div>
          {appMode.canMutate ? (
            <button
              ref={addTransactionButtonRef}
              type="button"
              className="button secondary"
              aria-expanded={formOpen}
              onClick={() => setFormOpen((open) => !open)}
            >
              <Plus aria-hidden="true" size={16} />
              <span>Add transaction</span>
            </button>
          ) : null}
        </div>
        {formOpen && appMode.canMutate ? (
          <section
            className="transaction-entry-section"
            aria-label="Add transaction"
          >
            <h2>Add transaction</h2>
            <AddTransactionForm
              instruments={instrumentsQuery.data ?? []}
              tradeDate={valuationDate ?? ""}
              onClose={handleCloseForm}
            />
          </section>
        ) : null}
        <AsyncBoundary
          isPending={transactionsQuery.isPending}
          isError={transactionsQuery.isError}
          isEmpty={(transactionsQuery.data?.length ?? 0) === 0}
          onRetry={() => void transactionsQuery.refetch()}
          emptyMessage={
            <p className="ledger-empty-state">
              No transactions yet.{" "}
              <LedgerEntryInvitation
                variant="transactions"
                canMutate={appMode.canMutate}
              />
            </p>
          }
        >
          <TransactionsTable
            transactions={transactionsQuery.data ?? []}
            instruments={instrumentsQuery.data ?? []}
            filter={filter}
            onFilterChange={setFilter}
            onRequestDelete={
              appMode.canMutate ? handleRequestDelete : undefined
            }
            showActions={appMode.canMutate}
          />
        </AsyncBoundary>
      </article>
      {deleteTarget && appMode.canMutate ? (
        <ConfirmDeleteTransactionDialog
          transaction={deleteTarget.transaction}
          instrumentName={deleteTarget.instrumentName}
          onCancel={handleCancelDelete}
          onConfirm={handleDelete}
        />
      ) : null}
    </section>
  );
}
