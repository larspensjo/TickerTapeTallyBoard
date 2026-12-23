interface RefreshStep {
  id: string;
  label: string;
}

export interface RefreshProgress {
  stage: "starting" | "step" | "finishing";
  steps: RefreshStep[];
  step_index: number | null;
  part: RefreshStep | null;
  done: number;
  total: number | null;
  prices_published: boolean;
}

/**
 * What snapshot of the backend's data a response belongs to, and what day the
 * backend thinks it is. Every data query names this, so two panels cannot show
 * numbers computed from different moments.
 */
export interface DataVersion {
  data_revision: string;
  valuation_date: string;
  prices_refreshing: boolean;
  refresh_progress: RefreshProgress | null;
}

function parseRevision(revision: string) {
  const split = revision.lastIndexOf(":");
  return {
    ledger: revision.slice(0, Math.max(split, 0)),
    counter: Number(revision.slice(split + 1)),
  };
}

/** The ledger a revision (`<ledger id>:<counter>`) belongs to. */
export function revisionLedger(revision: string): string {
  return parseRevision(revision).ledger;
}

/** Whether `a` names older data than `b`, of the same ledger. */
export function isOlderRevision(a: string, b: string): boolean {
  const [left, right] = [parseRevision(a), parseRevision(b)];
  return left.ledger === right.ledger && left.counter < right.counter;
}

export function versionToken(version: DataVersion): string {
  return `${version.data_revision}@${version.valuation_date}`;
}

export function selectSnapshot(version: DataVersion) {
  return {
    token: versionToken(version),
    revision: version.data_revision,
  };
}

export function selectValuationDate(version: DataVersion) {
  return version.valuation_date;
}

export function selectRefreshing(version: DataVersion) {
  return version.prices_refreshing;
}

export function selectRefreshProgress(version: DataVersion) {
  return version.refresh_progress ?? null;
}

export function heartbeatInterval({
  serverRefreshing,
  requestInFlight,
}: {
  serverRefreshing: boolean;
  requestInFlight: boolean;
}) {
  return serverRefreshing || requestInFlight ? 2000 : 15_000;
}
