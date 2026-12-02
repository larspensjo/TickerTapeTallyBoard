import { useId, useState } from "react";
import type { IgnoredLine } from "./importPreviewViewModel";
import { formatGroupedNumber } from "./valuationDisplay";

export function ImportIgnoredSecurities({
  line,
  disabled,
  onUnignore,
}: {
  line: IgnoredLine;
  disabled: boolean;
  onUnignore: (isin: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const listId = useId();
  const securities = line.count === 1 ? "security" : "securities";

  return (
    <section aria-label="Ignored securities">
      <div className="asset-meta-line">
        <span className="number">
          {`${formatGroupedNumber(line.count)} ignored ${securities}`}
        </span>
        <button
          type="button"
          className="button secondary compact"
          aria-expanded={expanded}
          aria-controls={listId}
          disabled={disabled}
          onClick={() => setExpanded((current) => !current)}
        >
          {expanded ? "Hide" : "Show"}
        </button>
      </div>
      <div id={listId} className="table-wrap" hidden={!expanded}>
        <table>
          <thead>
            <tr>
              <th>Security</th>
              <th>ISIN</th>
              <th>Ignored on</th>
              <th>Flags</th>
              <th>
                <span className="sr-only">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {line.entries.map((entry) => (
              <tr key={entry.isin}>
                <td>{entry.name}</td>
                <td className="number">{entry.isin}</td>
                <td>
                  <time className="number" dateTime={entry.ignoredOn}>
                    {entry.ignoredOn}
                  </time>
                </td>
                <td>
                  <div className="asset-badges">
                    {entry.flags.map((flag) => (
                      <span
                        key={flag.label}
                        className={
                          flag.tone === "warning"
                            ? "status-chip warning"
                            : "asset-subtle"
                        }
                      >
                        {flag.label}
                      </span>
                    ))}
                  </div>
                </td>
                <td>
                  <button
                    type="button"
                    className="button secondary compact"
                    aria-label={`Un-ignore ${entry.name}`}
                    disabled={disabled}
                    onClick={() => onUnignore(entry.isin)}
                  >
                    Un-ignore
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
