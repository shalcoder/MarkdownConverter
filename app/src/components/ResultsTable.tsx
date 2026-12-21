import { useMemo, useState } from "react";
import { formatDuration, getBaseName } from "../tauriApi";
import type { ConversionResult, ConversionStatus } from "../types";

type StatusFilter = "All" | ConversionStatus;

interface ResultsTableProps {
  results: ConversionResult[];
  busy: boolean;
  onExportReport: () => void;
}

const FILTER_OPTIONS: StatusFilter[] = ["All", "Converted", "Skipped", "Failed"];

export function ResultsTable({ results, busy, onExportReport }: ResultsTableProps) {
  const [filter, setFilter] = useState<StatusFilter>("All");

  const counts = useMemo(() => {
    const summary = { All: results.length, Converted: 0, Skipped: 0, Failed: 0 };
    for (const row of results) {
      summary[row.status] += 1;
    }
    return summary;
  }, [results]);

  const filtered = useMemo(() => {
    if (filter === "All") return results;
    return results.filter((row) => row.status === filter);
  }, [results, filter]);

  return (
    <section className="results-section" aria-label="Conversion results">
      <div className="results-header">
        <div className="results-title-group">
          <h2 className="section-title">Conversion results</h2>
          <div className="filter-pills" role="tablist" aria-label="Filter results by status">
            {FILTER_OPTIONS.map((option) => (
              <button
                key={option}
                type="button"
                role="tab"
                aria-selected={filter === option}
                className={`pill ${filter === option ? "is-active" : ""}`}
                onClick={() => setFilter(option)}
              >
                {option}
                <span className="pill-count">{counts[option]}</span>
              </button>
            ))}
          </div>
        </div>

        <button
          type="button"
          className="btn"
          disabled={busy || results.length === 0}
          onClick={onExportReport}
        >
          Export report
        </button>
      </div>

      <div className="table-card">
        {filtered.length === 0 ? (
          <div className="empty-state">
            {results.length === 0 ? (
              <>
                <div className="empty-title">No conversion results yet</div>
                <div className="muted small-text">
                  Add files or folders above (or drop them anywhere in the window) and click{" "}
                  <strong>Convert</strong>.
                </div>
              </>
            ) : (
              <>
                <div className="empty-title">No {filter.toLowerCase()} items</div>
                <div className="muted small-text">
                  Switch the status filter to see all {results.length} result(s).
                </div>
              </>
            )}
          </div>
        ) : (
          <div className="table-scroll">
            <table className="results-table">
              <thead>
                <tr>
                  <th className="col-source">Source</th>
                  <th className="col-status">Status</th>
                  <th className="col-engine">Engine</th>
                  <th className="col-details">Details</th>
                  <th className="col-time">Time</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((row, idx) => (
                  <tr key={`${row.source || "job"}-${row.destination}-${idx}`}>
                    <td className="col-source" title={row.source || row.engineUsed}>
                      {row.source ? getBaseName(row.source) : row.engineUsed}
                    </td>
                    <td className="col-status">
                      <span className={`status-badge status-${row.status.toLowerCase()}`}>
                        {row.status}
                      </span>
                    </td>
                    <td className="col-engine">
                      <span className="engine-tag">{row.engineUsed}</span>
                    </td>
                    <td className="col-details" title={row.details}>
                      {row.details}
                    </td>
                    <td className="col-time">{formatDuration(row.durationMs)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </section>
  );
}
