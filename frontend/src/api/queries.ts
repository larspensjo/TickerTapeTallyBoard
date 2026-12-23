import {
  keepPreviousData,
  type UseQueryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { apiGet, apiSend, apiSendBytes, apiSendWithStatus } from "./client";
import {
  type DataVersion,
  heartbeatInterval,
  selectSnapshot,
} from "./dataVersion";
import { normalizeRebalanceAmount } from "./rebalanceAmount";
import type {
  Conviction,
  CreateInstrumentInput,
  DateRange,
  FundamentalsCorrection,
  FundamentalsPreview,
  GainsPeriod,
  GainsResponse,
  HealthResponse,
  HoldingsResponse,
  ImportIgnoreEntry,
  ImportPreview,
  ImportPreviewMode,
  ImportResult,
  ImportSource,
  ImportUnignoreResult,
  Instrument,
  InstrumentFundamentals,
  InstrumentLookupResponse,
  OpportunitiesResponse,
  OpportunityWindow,
  PriceHistoryResponse,
  PriceStatusResponse,
  RebalanceRankBy,
  RebalanceResponse,
  RefreshPricesInput,
  RefreshPricesResult,
  ReturnMethod,
  RollbackResult,
  Transaction,
  TransactionType,
  ValueHistoryResponse,
} from "./types";

/**
 * The backend's snapshot heartbeat. Polled quickly while a price refresh runs,
 * slowly otherwise, and re-checked when the window regains focus. Everything
 * else keys off it, so this is the only query that decides when the app as a
 * whole moves to newer data. The refresh controller owns the polling interval.
 */
export function useDataVersion<T = DataVersion>(
  select?: (version: DataVersion) => T,
  refreshPolling?: { requestInFlight: boolean },
) {
  return useQuery({
    queryKey: ["data-version"],
    queryFn: () => apiGet<DataVersion>("/api/data-version"),
    select,
    refetchInterval: refreshPolling
      ? (query) =>
          heartbeatInterval({
            serverRefreshing: query.state.data?.prices_refreshing === true,
            requestInFlight: refreshPolling.requestInFlight,
          })
      : false,
    // A hidden tab stops polling; returning to it re-checks immediately, which
    // is what the focus refetch is for.
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: true,
    staleTime: 0,
  });
}

/**
 * Define a data query that belongs to one snapshot. The token is part of the
 * cache key, so results from different snapshots can never share an entry, and
 * a version change refetches every panel together.
 *
 * Previous data is kept by default while the new snapshot loads, so a panel
 * shows the older numbers briefly rather than emptying out on every refresh,
 * transaction or restart.
 *
 * A response that names a revision other than the one asked for means the
 * snapshot moved while the request was in flight. Rechecking the version is
 * enough: the token changes and everything refetches together.
 */
interface VersionedQueryOptions<T> {
  enabled?: boolean;
  keepPreviousData?: boolean;
  refetchInterval?: UseQueryOptions<T>["refetchInterval"];
  refetchIntervalInBackground?: boolean;
}

function useVersionedQuery<T>(
  key: readonly unknown[],
  path: string,
  options: VersionedQueryOptions<T> = {},
) {
  const queryClient = useQueryClient();
  const version = useDataVersion(selectSnapshot);
  const token = version.data?.token ?? null;
  const requestedRevision = version.data?.revision ?? null;

  const query = useQuery({
    queryKey: [key[0], token, ...key.slice(1)],
    queryFn: async () => {
      const data = await apiGet<T>(path);
      const served = (data as { data_revision?: string } | null)?.data_revision;
      if (served !== undefined && served !== requestedRevision) {
        void queryClient.invalidateQueries({ queryKey: ["data-version"] });
      }
      return data;
    },
    enabled: token !== null && (options.enabled ?? true),
    placeholderData:
      options.keepPreviousData === false ? undefined : keepPreviousData,
    refetchInterval: options.refetchInterval,
    refetchIntervalInBackground: options.refetchIntervalInBackground,
  });

  const versionUnavailable = token === null && version.isError;
  return {
    ...query,
    error: query.error ?? (versionUnavailable ? version.error : null),
    isError: query.isError || versionUnavailable,
    isPending: query.isPending && !versionUnavailable,
    refetch: versionUnavailable ? version.refetch : query.refetch,
  };
}

export function useInstruments() {
  return useVersionedQuery<Instrument[]>(["instruments"], "/api/instruments");
}

export function useHealth() {
  return useQuery({
    queryKey: ["health"],
    queryFn: () => apiGet<HealthResponse>("/api/health"),
  });
}

export function useTransactions() {
  return useVersionedQuery<Transaction[]>(
    ["transactions"],
    "/api/transactions",
  );
}

export function lookupInstrument(query: string) {
  const search = new URLSearchParams({ query });
  return apiGet<InstrumentLookupResponse>(`/api/instruments/lookup?${search}`);
}

export function useHoldings(
  includeWatchlist = false,
  options: VersionedQueryOptions<HoldingsResponse> = {},
) {
  const search = new URLSearchParams();
  if (includeWatchlist) search.set("include_watchlist", "true");
  const qs = search.toString();
  return useVersionedQuery<HoldingsResponse>(
    ["holdings", includeWatchlist],
    `/api/holdings${qs ? `?${qs}` : ""}`,
    options,
  );
}

export interface GainsParams {
  includeClosedPositions?: boolean;
  period?: GainsPeriod;
  startDate?: string | null;
  endDate?: string | null;
  method?: ReturnMethod;
}

export function useGains(params: GainsParams = {}) {
  const {
    includeClosedPositions = false,
    period,
    startDate,
    endDate,
    method,
  } = params;
  const search = new URLSearchParams();
  if (includeClosedPositions) search.set("include_closed", "true");
  if (period) search.set("period", period);
  const usesExplicitRange = period === undefined || period === "custom";
  const effectiveStartDate = usesExplicitRange ? startDate : null;
  const effectiveEndDate = usesExplicitRange ? endDate : null;
  if (effectiveStartDate) search.set("start_date", effectiveStartDate);
  if (effectiveEndDate) search.set("end_date", effectiveEndDate);
  if (method) search.set("method", method);
  const qs = search.toString();

  return useVersionedQuery<GainsResponse>(
    [
      "gains",
      includeClosedPositions,
      period ?? null,
      effectiveStartDate ?? null,
      effectiveEndDate ?? null,
      method ?? null,
    ],
    `/api/gains${qs ? `?${qs}` : ""}`,
  );
}

export type { DateRange, ReturnMethod };

export function usePriceStatus() {
  return useVersionedQuery<PriceStatusResponse>(
    ["price-status"],
    "/api/prices/status",
    {
      refetchInterval: (query) => (query.state.data?.refreshing ? 2000 : false),
      refetchIntervalInBackground: true,
    },
  );
}

export function useInstrumentPrices(id: number | null) {
  return useVersionedQuery<PriceHistoryResponse>(
    ["instrument-prices", id],
    `/api/instruments/${id}/prices`,
    { enabled: id !== null, keepPreviousData: false },
  );
}

export function usePortfolioValueHistory() {
  return useVersionedQuery<ValueHistoryResponse>(
    ["portfolio-value-history"],
    "/api/portfolio/value-history",
  );
}

export function useRebalancePlan(
  amount: string | null,
  rankBy: RebalanceRankBy,
) {
  const normalizedAmount = normalizeRebalanceAmount(amount);

  return useVersionedQuery<RebalanceResponse>(
    ["rebalance", normalizedAmount, rankBy],
    `/api/rebalance?amount=${encodeURIComponent(
      normalizedAmount ?? "",
    )}&rank_by=${rankBy}`,
    { enabled: normalizedAmount !== null },
  );
}

/**
 * Held assets with their share-price change over a page-local window. Previous
 * data is kept while another window loads; the page relies on the response's
 * own period to avoid naming a window it is not showing.
 */
export function useOpportunities(recentWindow: OpportunityWindow) {
  return useVersionedQuery<OpportunitiesResponse>(
    ["opportunities", recentWindow],
    `/api/opportunities?window=${recentWindow}`,
  );
}

export type NewInstrumentInput = CreateInstrumentInput;

export interface UpsertInstrumentResult {
  status: number;
  instrument: Instrument;
}

export interface NewTransactionInput {
  instrument_id: number;
  type: TransactionType;
  trade_date: string;
  quantity: number;
  price?: string;
  dividend_per_share?: string;
  currency?: string;
  fx_rate_to_base?: string;
  brokerage?: string;
  note?: string;
}

export function useUpsertInstrument() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async (
      input: NewInstrumentInput,
    ): Promise<UpsertInstrumentResult> => {
      const response = await apiSendWithStatus<Instrument>(
        "POST",
        "/api/instruments",
        input,
      );
      return { status: response.status, instrument: response.body };
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export interface ConvictionChange {
  instrument_id: number;
  conviction: Conviction;
  /** The saved value this replaces; the save is refused if it has moved. */
  expected_conviction: Conviction;
}

/** Save one instrument's conviction (Asset Detail). */
export function useUpdateInstrumentConviction() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      instrumentId,
      conviction,
    }: {
      instrumentId: number;
      conviction: Conviction;
    }) =>
      apiSend<Instrument>(
        "PUT",
        `/api/instruments/${instrumentId}/conviction`,
        { conviction },
      ),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export function useDeleteInstrument() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (instrumentId: number) =>
      apiSend<void>("DELETE", `/api/instruments/${instrumentId}`, undefined),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

/**
 * Apply several conviction changes at once (Holdings apply-all). The backend
 * validates every change and writes them in one transaction; targets are
 * pool-wide, so holdings must refetch after applying. Resolves to the first
 * data revision that contains the changes, if the backend named one.
 */
export function useUpdateInstrumentConvictions() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async (input: {
      changes: ConvictionChange[];
      ledger_id: string;
    }) => {
      const response = await apiSendWithStatus<Instrument[]>(
        "PUT",
        "/api/instruments/convictions",
        input,
      );
      return response.revision;
    },
    // A refusal means the lists are out of date, but it does not move the
    // revision, so they would not refetch by themselves.
    onError: () => {
      void queryClient.invalidateQueries({ queryKey: ["holdings"] });
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export function useCreateTransaction() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (input: NewTransactionInput) =>
      apiSend<Transaction>("POST", "/api/transactions", input),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export function useDeleteTransaction() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (id: number) =>
      apiSend<void>("DELETE", `/api/transactions/${id}`, undefined),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export const PRICE_REFRESH_MUTATION_KEY = ["price-refresh"] as const;

export function useRefreshPrices() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationKey: PRICE_REFRESH_MUTATION_KEY,
    mutationFn: (input: RefreshPricesInput = { mode: "latest" }) =>
      apiSend<RefreshPricesResult>("POST", "/api/prices/refresh", input),
    onMutate: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

interface PreviewImportParams {
  source: ImportSource;
  exclude?: string[];
  mode?: ImportPreviewMode;
}

export function importPreviewPath({
  source,
  exclude,
  mode,
}: PreviewImportParams): string {
  const params = new URLSearchParams();
  // An explicit empty set overrides the backend's default exclusions.
  if (exclude !== undefined) {
    params.set("exclude", exclude.join(","));
  }
  if (mode) {
    params.set("mode", mode);
  }
  const query = params.toString();
  return `/api/import/${source}/preview${query ? `?${query}` : ""}`;
}

export function usePreviewImport() {
  return useMutation({
    mutationFn: ({
      file,
      ...params
    }: PreviewImportParams & { file: ArrayBuffer }) =>
      apiSendBytes<ImportPreview>("POST", importPreviewPath(params), file),
  });
}

function importIgnoreListPath(encodedIsin: string): string {
  return `/api/import/avanza/ignore-list/${encodedIsin}`;
}

export function ignoreSecurity({ isin, name }: { isin: string; name: string }) {
  return apiSend<ImportIgnoreEntry>(
    "PUT",
    importIgnoreListPath(encodeURIComponent(isin)),
    { name },
  );
}

export function unignoreSecurity(isin: string) {
  return apiSend<ImportUnignoreResult>(
    "DELETE",
    importIgnoreListPath(encodeURIComponent(isin)),
    undefined,
  );
}

export function useIgnoreSecurity() {
  return useMutation({ mutationFn: ignoreSecurity });
}

export function useUnignoreSecurity() {
  return useMutation({ mutationFn: unignoreSecurity });
}

interface CommitImportParams {
  source: ImportSource;
  allowDuplicate: boolean;
  preview: Pick<ImportPreview, "excluded">;
  selected: Record<string, boolean>;
  mode?: "replace" | "append";
  replaceBatchId?: number;
  confirmChanges?: string;
  convictionKeep?: string[];
  convictionToOther?: string[];
}

export function importCommitPath({
  source,
  allowDuplicate,
  preview,
  selected,
  mode,
  replaceBatchId,
  confirmChanges,
  convictionKeep,
  convictionToOther,
}: CommitImportParams): string {
  const params = new URLSearchParams();
  // Sharesight's preview does not apply exclusions. Its commit still does.
  const exclude =
    source === "avanza"
      ? preview.excluded
      : Object.keys(selected).filter((key) => selected[key] === false);

  if (allowDuplicate) {
    params.set("allow_duplicate", "true");
  }
  if (exclude.length > 0) {
    params.set("exclude", exclude.join(","));
  }
  if (mode) {
    params.set("mode", mode);
  }
  if (replaceBatchId !== undefined) {
    params.set("replace_batch_id", String(replaceBatchId));
  }
  if (confirmChanges) {
    params.set("confirm_changes", confirmChanges);
  }
  if (convictionKeep?.length) {
    params.set("conviction_keep", convictionKeep.join(","));
  }
  if (convictionToOther?.length) {
    params.set("conviction_to_other", convictionToOther.join(","));
  }
  const query = params.toString();
  return `/api/import/${source}/commit${query ? `?${query}` : ""}`;
}

export function useCommitImport() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      file,
      ...params
    }: CommitImportParams & { file: ArrayBuffer }) =>
      apiSendBytes<ImportResult>("POST", importCommitPath(params), file),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export function useRollbackImport() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (batchId: number) =>
      apiSendBytes<RollbackResult>(
        "POST",
        `/api/import/rollback/${batchId}`,
        new ArrayBuffer(0),
      ),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}

export function useInstrumentFundamentals(id: number | null) {
  return useVersionedQuery<InstrumentFundamentals>(
    ["instrument-fundamentals", id],
    `/api/instruments/${id}/fundamentals`,
    { enabled: id !== null, keepPreviousData: false },
  );
}
export function useCorrectFundamentalsSource(id: number) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      automatic,
      input,
    }: {
      automatic: boolean;
      input: FundamentalsCorrection;
    }) =>
      apiSend<void>(
        automatic ? "DELETE" : "PUT",
        `/api/instruments/${id}/fundamentals-source${automatic && input.previous_link ? `?${new URLSearchParams({ previous_link: input.previous_link })}` : ""}`,
        automatic ? undefined : input,
      ),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["data-version"] });
    },
  });
}
export function usePreviewFundamentalsSource(id: number) {
  return useMutation({
    mutationFn: (symbol: string) =>
      apiGet<FundamentalsPreview>(
        `/api/instruments/${id}/fundamentals-source/preview?${new URLSearchParams({ symbol })}`,
      ),
  });
}
