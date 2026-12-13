import {
  createColumnHelper,
  flexRender,
  type SortingState,
  useTable,
} from "@tanstack/react-table";
import { ChevronDown, ChevronUp } from "lucide-react";
import { useMemo } from "react";
import type { Instrument, Transaction } from "../api/types";
import { InstrumentCell } from "./InstrumentCell";
import { usePersistentSorting } from "./persistence";
import { DATA_TABLE_FEATURES } from "./tableFeatures";
import {
  FormattedNumber,
  formatGroupedNumber,
  formatUnitPrice,
} from "./valuationDisplay";

interface Row {
  transaction: Transaction;
  name: string;
  symbol: string;
  ticker: string | null;
  search: string;
}

const columnHelper = createColumnHelper<typeof DATA_TABLE_FEATURES, Row>();

const numericColumns = new Set(["trade_date", "quantity", "price"]);

const TRANSACTIONS_SORTING_KEY = "transactions.sorting";
const TRANSACTIONS_DEFAULT_SORTING: SortingState = [];
const TRANSACTIONS_SORTABLE_IDS = new Set([
  "trade_date",
  "type",
  "instrument",
  "quantity",
  "price",
]);

export function TransactionsTable({
  transactions,
  instruments,
  filter = "",
  onFilterChange,
  onRequestDelete,
  showToolbar = true,
  showActions = true,
}: {
  transactions: Transaction[];
  instruments: Instrument[];
  filter?: string;
  onFilterChange?: (filter: string) => void;
  onRequestDelete?: (
    transaction: Transaction,
    instrumentName: string,
    trigger: HTMLButtonElement,
  ) => void;
  showToolbar?: boolean;
  showActions?: boolean;
}) {
  const [sorting, handleSortingChange] = usePersistentSorting(
    TRANSACTIONS_SORTING_KEY,
    TRANSACTIONS_SORTABLE_IDS,
    TRANSACTIONS_DEFAULT_SORTING,
  );

  const byId = useMemo(() => {
    const map = new Map<number, Instrument>();
    for (const instrument of instruments) {
      map.set(instrument.id, instrument);
    }
    return map;
  }, [instruments]);

  const rows = useMemo<Row[]>(
    () =>
      transactions.map((transaction) => {
        const instrument = byId.get(transaction.instrument_id);
        const missingInstrumentLabel = `#${transaction.instrument_id}`;
        const name = instrument?.name ?? missingInstrumentLabel;
        const symbol = instrument?.symbol ?? "";
        const exchange = instrument?.exchange ?? "";
        return {
          transaction,
          name,
          symbol,
          ticker: instrument?.ticker ?? null,
          search: [
            transaction.trade_date,
            transaction.type,
            name,
            symbol,
            instrument?.ticker ?? "",
            exchange,
            transaction.quantity.toString(),
            transaction.price ?? "",
            transaction.dividend_per_share ?? "",
            transaction.currency ?? "",
            transaction.note ?? "",
          ]
            .join(" ")
            .toLowerCase(),
        };
      }),
    [transactions, byId],
  );

  const columns = useMemo(
    () =>
      columnHelper.columns([
        columnHelper.accessor((row) => row.transaction.trade_date, {
          id: "trade_date",
          header: "Date",
          cell: (info) => info.getValue(),
        }),
        columnHelper.accessor((row) => row.transaction.type, {
          id: "type",
          header: "Type",
          cell: (info) => <span className="type-chip">{info.getValue()}</span>,
        }),
        columnHelper.accessor((row) => row.name, {
          id: "instrument",
          header: "Instrument",
          cell: (info) => (
            <InstrumentCell
              instrumentId={info.row.original.transaction.instrument_id}
              name={info.row.original.name}
              ticker={info.row.original.ticker}
            />
          ),
        }),
        columnHelper.accessor((row) => row.transaction.quantity, {
          id: "quantity",
          header: "Qty",
          cell: (info) => formatGroupedNumber(info.getValue()),
        }),
        columnHelper.accessor(
          (row) =>
            row.transaction.price ?? row.transaction.dividend_per_share ?? "",
          {
            id: "price",
            header: "Price / dividend",
            cell: (info) => {
              const { dividend_per_share, price, currency } =
                info.row.original.transaction;
              const value = price ?? dividend_per_share;
              return value ? (
                <FormattedNumber
                  value={formatUnitPrice(value)}
                  prefix={currency ?? ""}
                />
              ) : (
                "-"
              );
            },
          },
        ),
        ...(showActions && onRequestDelete
          ? [
              columnHelper.display({
                id: "actions",
                header: "",
                cell: (info) => {
                  const { name, transaction } = info.row.original;
                  return (
                    <button
                      type="button"
                      className="button outline"
                      aria-label={`Delete ${name} ${transaction.type} ${transaction.trade_date}…`}
                      onClick={(event) =>
                        onRequestDelete(transaction, name, event.currentTarget)
                      }
                    >
                      Delete…
                    </button>
                  );
                },
              }),
            ]
          : []),
      ]),
    [showActions, onRequestDelete],
  );

  const table = useTable({
    features: DATA_TABLE_FEATURES,
    data: rows,
    columns,
    state: { sorting, globalFilter: filter },
    onSortingChange: handleSortingChange,
    globalFilterFn: (row, _columnId, filterValue) =>
      row.original.search.includes(String(filterValue).trim().toLowerCase()),
  });

  return (
    <>
      {showToolbar ? (
        <div className="table-toolbar">
          <input
            className="filter-input"
            type="search"
            placeholder="Filter instrument"
            value={filter}
            onChange={(event) => onFilterChange?.(event.target.value)}
          />
        </div>
      ) : null}
      <div className="table-wrap">
        <table>
          <thead>
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id}>
                {headerGroup.headers.map((header) => {
                  if (header.column.id === "actions") {
                    return <th key={header.id} className="action-head" />;
                  }

                  if (!header.column.getCanSort()) {
                    return (
                      <th key={header.id}>
                        {flexRender(
                          header.column.columnDef.header,
                          header.getContext(),
                        )}
                      </th>
                    );
                  }

                  const sorted = header.column.getIsSorted();
                  return (
                    <th
                      key={header.id}
                      className={
                        numericColumns.has(header.column.id)
                          ? "sortable number-head"
                          : "sortable"
                      }
                    >
                      <button
                        type="button"
                        className="sort-button"
                        onClick={header.column.getToggleSortingHandler()}
                      >
                        {flexRender(
                          header.column.columnDef.header,
                          header.getContext(),
                        )}
                        {sorted === "asc" ? (
                          <ChevronUp aria-hidden="true" size={12} />
                        ) : sorted === "desc" ? (
                          <ChevronDown aria-hidden="true" size={12} />
                        ) : null}
                      </button>
                    </th>
                  );
                })}
              </tr>
            ))}
          </thead>
          <tbody>
            {table.getRowModel().rows.map((row) => (
              <tr key={row.id}>
                {row.getVisibleCells().map((cell) => {
                  if (cell.column.id === "actions") {
                    return (
                      <td key={cell.id} className="action-cell">
                        {flexRender(
                          cell.column.columnDef.cell,
                          cell.getContext(),
                        )}
                      </td>
                    );
                  }

                  return (
                    <td
                      key={cell.id}
                      className={
                        numericColumns.has(cell.column.id)
                          ? "number"
                          : undefined
                      }
                    >
                      {flexRender(
                        cell.column.columnDef.cell,
                        cell.getContext(),
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
