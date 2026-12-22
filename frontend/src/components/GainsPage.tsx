import { useMemo, useReducer, useState } from "react";
import { type ReturnMethod, useGains } from "../api/queries";
import type { DateRange } from "../api/types";
import { AsyncBoundary } from "./AsyncBoundary";
import type { DatePreset } from "./DateRangeSelector";
import { GainsTable } from "./GainsTable";
import { LedgerEntryInvitation } from "./LedgerEntryInvitation";
import { isBoolean, loadSetting, saveSetting } from "./persistence";
import { displayedGainsPeriod } from "./portfolioValueViewModel";
import { loadReturnMethod, saveReturnMethod } from "./returnMethodPreference";
import { useAppMode } from "./useAppMode";

const INCLUDE_CLOSED_POSITIONS_KEY = "gains.includeClosedPositions";

export interface GainsPageState {
  includeClosedPositions: boolean;
  returnMethod: ReturnMethod;
}

export type GainsPageAction =
  | { type: "closedPositionsToggled"; includeClosedPositions: boolean }
  | { type: "returnMethodChanged"; returnMethod: ReturnMethod };

export interface GainsPageProps {
  selectedDatePreset: DatePreset;
  customRange: DateRange;
  valuationDate: string | null;
  onDatePresetChange: (datePreset: DatePreset) => void;
  onDateRangeChange: (dateRange: DateRange) => void;
}

export function gainsPageReducer(
  state: GainsPageState,
  action: GainsPageAction,
): GainsPageState {
  switch (action.type) {
    case "closedPositionsToggled":
      return {
        ...state,
        includeClosedPositions: action.includeClosedPositions,
      };
    case "returnMethodChanged":
      return { ...state, returnMethod: action.returnMethod };
  }
}

export function GainsPage({
  selectedDatePreset,
  customRange,
  valuationDate,
  onDatePresetChange,
  onDateRangeChange,
}: GainsPageProps) {
  const { canMutate } = useAppMode();
  const [filter, setFilter] = useState("");
  const [state, dispatch] = useReducer(gainsPageReducer, undefined, () => ({
    includeClosedPositions: loadSetting(
      INCLUDE_CLOSED_POSITIONS_KEY,
      isBoolean,
      false,
    ),
    returnMethod: loadReturnMethod(),
  }));

  const gainsQuery = useGains({
    includeClosedPositions: state.includeClosedPositions,
    period: selectedDatePreset,
    ...(selectedDatePreset === "custom"
      ? { startDate: customRange.startDate, endDate: customRange.endDate }
      : {}),
    method: state.returnMethod,
  });
  const reportPeriod = gainsQuery.data?.report_period;
  const isUpdating = gainsQuery.isPlaceholderData;
  const displayedPeriod = useMemo(
    () => displayedGainsPeriod(selectedDatePreset, reportPeriod, isUpdating),
    [selectedDatePreset, reportPeriod, isUpdating],
  );

  return (
    <section className="board-grid single">
      <article className="panel ledger-panel">
        <AsyncBoundary
          isPending={gainsQuery.isPending}
          isError={gainsQuery.isError}
          isEmpty={(gainsQuery.data?.rows.length ?? 0) === 0}
          onRetry={() => void gainsQuery.refetch()}
          emptyMessage={
            <p className="ledger-empty-state">
              No valued holdings yet.{" "}
              <LedgerEntryInvitation
                variant="elsewhere"
                canMutate={canMutate}
              />
              {canMutate ? " Then refresh prices." : null}
            </p>
          }
        >
          <GainsTable
            rows={gainsQuery.data?.rows ?? []}
            totals={gainsQuery.data?.totals}
            percentageMethod={gainsQuery.data?.percentage_method}
            filter={filter}
            onFilterChange={setFilter}
            includeClosedPositions={state.includeClosedPositions}
            onIncludeClosedPositionsChange={(includeClosedPositions) => {
              saveSetting(
                INCLUDE_CLOSED_POSITIONS_KEY,
                includeClosedPositions,
                isBoolean,
              );
              dispatch({
                type: "closedPositionsToggled",
                includeClosedPositions,
              });
            }}
            customRange={customRange}
            selectedDatePreset={selectedDatePreset}
            displayedPeriod={displayedPeriod}
            isUpdating={isUpdating}
            onDatePresetChange={onDatePresetChange}
            onDateRangeChange={onDateRangeChange}
            valuationDate={valuationDate}
            displayPercentKind={gainsQuery.data?.display_percent_kind}
            returnMethod={state.returnMethod}
            onReturnMethodChange={(returnMethod) => {
              saveReturnMethod(returnMethod);
              dispatch({ type: "returnMethodChanged", returnMethod });
            }}
          />
        </AsyncBoundary>
      </article>
    </section>
  );
}
