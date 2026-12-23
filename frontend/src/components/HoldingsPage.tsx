import { Plus } from "lucide-react";
import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { useHoldings } from "../api/queries";
import {
  AddInstrumentDialog,
  type AddInstrumentSubmission,
  createInitialAddInstrumentState,
  revealAddInstrumentIntent,
} from "./AddInstrumentDialog";
import { AsyncBoundary } from "./AsyncBoundary";
import { HoldingsTable } from "./HoldingsTable";
import {
  convictionEditsToChanges,
  droppedConvictionNote,
  keptConvictionEditsNote,
  withSavedConvictions,
} from "./holdingsConviction";
import { LedgerEntryInvitation } from "./LedgerEntryInvitation";
import { useAppMode } from "./useAppMode";
import type { ConvictionEditingSession } from "./useConvictionEditing";

export interface HoldingsPageState {
  includeWatchlist: boolean;
}

export type HoldingsPageAction = {
  type: "includeWatchlistChanged";
  includeWatchlist: boolean;
};

export const initialHoldingsPageState: HoldingsPageState = {
  includeWatchlist: false,
};

export function holdingsPageReducer(
  state: HoldingsPageState,
  action: HoldingsPageAction,
): HoldingsPageState {
  switch (action.type) {
    case "includeWatchlistChanged":
      if (state.includeWatchlist === action.includeWatchlist) {
        return state;
      }
      return { ...state, includeWatchlist: action.includeWatchlist };
  }

  return state;
}

export function HoldingsPage({
  convictionEditing,
}: {
  convictionEditing: ConvictionEditingSession;
}) {
  const [filter, setFilter] = useState("");
  const [addInstrumentOpen, setAddInstrumentOpen] = useState(false);
  const [addInstrumentNotice, setAddInstrumentNotice] = useState<string | null>(
    null,
  );
  const [highlightRequest, setHighlightRequest] = useState<{
    instrumentId: number;
    token: number;
  } | null>(null);
  const nextHighlightToken = useRef(0);
  const [state, dispatch] = useReducer(
    holdingsPageReducer,
    initialHoldingsPageState,
  );
  const holdingsQuery = useHoldings(state.includeWatchlist);
  const { canMutate } = useAppMode();
  const { edits, justSaved, dropped } = convictionEditing.state;
  const received = holdingsQuery.data;
  const holdings = useMemo(
    () =>
      received
        ? withSavedConvictions(
            received.data_revision,
            received.holdings,
            justSaved,
          )
        : [],
    [received, justSaved],
  );
  const pendingChanges = convictionEditsToChanges(edits);
  const hiddenWatchlistPoolCount =
    holdingsQuery.data?.hidden_watchlist_pool_count ?? 0;

  useEffect(() => {
    if (!addInstrumentNotice) {
      return;
    }

    const timer = setTimeout(() => setAddInstrumentNotice(null), 6000);
    return () => clearTimeout(timer);
  }, [addInstrumentNotice]);

  const handleInstrumentCreated = (result: AddInstrumentSubmission) => {
    const revealIntent = revealAddInstrumentIntent({
      ...createInitialAddInstrumentState(),
      result,
    });

    if (revealIntent) {
      dispatch({
        type: "includeWatchlistChanged",
        includeWatchlist: revealIntent.includeWatchlist,
      });
      nextHighlightToken.current += 1;
      setHighlightRequest({
        instrumentId: revealIntent.instrumentId,
        token: nextHighlightToken.current,
      });
    }
    setAddInstrumentNotice(
      result.messages.length > 0 ? result.messages.join(" ") : null,
    );
    setAddInstrumentOpen(false);
  };

  return (
    <section className="board-grid single">
      <article className="panel ledger-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Portfolio</p>
            <h1>Holdings</h1>
          </div>
          {canMutate ? (
            <button
              type="button"
              className="button secondary"
              onClick={() => setAddInstrumentOpen(true)}
            >
              <Plus aria-hidden="true" size={16} />
              <span>Add instrument</span>
            </button>
          ) : null}
        </div>
        {addInstrumentNotice ? (
          <div className="holdings-banner" role="status">
            <span className="status-chip compact">Instrument added</span>
            <p>{addInstrumentNotice}</p>
          </div>
        ) : null}
        {dropped.length > 0 ? (
          <div className="holdings-banner" role="alert">
            <span className="status-chip compact">Not saved</span>
            <div className="holdings-banner-notes">
              {dropped.map((drop) => (
                <p key={drop.instrumentId}>{droppedConvictionNote(drop)}</p>
              ))}
            </div>
            <button
              type="button"
              className="button secondary compact"
              onClick={() =>
                convictionEditing.dispatch({ type: "droppedDismissed" })
              }
            >
              Dismiss
            </button>
          </div>
        ) : null}
        <AsyncBoundary
          isPending={holdingsQuery.isPending}
          isError={holdingsQuery.isError}
          isEmpty={
            holdings.length === 0 &&
            hiddenWatchlistPoolCount === 0 &&
            pendingChanges.length === 0
          }
          errorMessage={[
            "Could not load data.",
            keptConvictionEditsNote(pendingChanges.length),
          ]
            .filter(Boolean)
            .join(" ")}
          onRetry={() => void holdingsQuery.refetch()}
          emptyMessage={
            <p className="ledger-empty-state">
              No holdings yet.{" "}
              <LedgerEntryInvitation
                variant="elsewhere"
                canMutate={canMutate}
              />
            </p>
          }
        >
          <HoldingsTable
            holdings={holdings}
            filter={filter}
            onFilterChange={setFilter}
            includeWatchlist={state.includeWatchlist}
            onIncludeWatchlistChange={(includeWatchlist) =>
              dispatch({ type: "includeWatchlistChanged", includeWatchlist })
            }
            hiddenWatchlistPoolCount={hiddenWatchlistPoolCount}
            highlightRequest={highlightRequest}
            convictionEditing={
              canMutate
                ? {
                    edits,
                    pendingChanges,
                    dispatch: convictionEditing.dispatch,
                    revision: received?.data_revision ?? "",
                    onSave: () => void convictionEditing.save(),
                    isSaving: convictionEditing.isSaving,
                    error: convictionEditing.error
                      ? `Could not save conviction changes: ${convictionEditing.error}`
                      : null,
                  }
                : null
            }
          />
        </AsyncBoundary>
        {addInstrumentOpen && canMutate ? (
          <AddInstrumentDialog
            onClose={() => setAddInstrumentOpen(false)}
            onCreated={handleInstrumentCreated}
          />
        ) : null}
      </article>
    </section>
  );
}
