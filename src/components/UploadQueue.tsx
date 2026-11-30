import type { ConnectionIdentity, HistoryEntry, UploadOptions } from "../types";

export type QueueStatus = "queued" | "uploading" | "done" | "failed" | "cancelled" | "stale";

export interface QueueItem {
  key: string;
  path: string;
  name: string;
  isFolder: boolean;
  temporary: boolean;
  status: QueueStatus;
  identity: ConnectionIdentity;
  options: UploadOptions;
  sent: number;
  total?: number;
  size?: number;
  error?: string;
  entry?: HistoryEntry;
}

interface Props {
  items: QueueItem[];
  t: (key: string, values?: Record<string, string | number>) => string;
  onCancelAll: () => void;
  onClearFinished: () => void;
  transitioning: boolean;
}

const active = (item: QueueItem) => item.status === "queued" || item.status === "uploading";

export default function UploadQueue({ items, t, onCancelAll, onClearFinished, transitioning }: Props) {
  const hasActive = items.some(active);
  const hasFinished = items.some((item) => !active(item));

  return (
    <section className="ledger-panel outbox-panel">
      <div className="panel-head">
        <h2>{t("queueTitle")}</h2>
        <div className="row tight">
          {hasActive && (
            <button className="link small danger" disabled={transitioning} onClick={onCancelAll}>
              {t("cancelAll")}
            </button>
          )}
          {hasFinished && (
            <button className="link small" disabled={transitioning} onClick={onClearFinished}>
              {t("clearFinished")}
            </button>
          )}
        </div>
      </div>
      {items.length === 0 ? (
        <div className="queue-empty">
          <p className="muted small">{t("queueEmpty")}</p>
        </div>
      ) : (
        <ul className="queue">
        {items.map((item) => {
          const percent =
            item.status === "uploading" && item.total
              ? Math.min(100, Math.round((item.sent / item.total) * 100))
              : item.status === "done"
                ? 100
                : 0;
          const progressText =
            item.status === "uploading" && item.total
              ? t("progress", {
                  done: Math.round((item.sent / 1024 / 1024) * 10) / 10 + " MB",
                  total: Math.round((item.total / 1024 / 1024) * 10) / 10 + " MB",
                })
              : null;
          const statusText =
            progressText ??
            t(`status${item.status.charAt(0).toUpperCase()}${item.status.slice(1)}`);
          const announce = !active(item);
          return (
            <li key={item.key} className={`queue-item status-${item.status}`}>
              <div className="queue-line">
                <span className="queue-name" title={item.path}>
                  {item.name}
                </span>
                <span
                  className="queue-status"
                  role={announce ? "status" : undefined}
                  aria-live={announce ? "polite" : undefined}
                  aria-label={announce ? `${item.name}: ${statusText}` : undefined}
                >
                  {statusText}
                </span>
              </div>
              <div className="queue-meta">
                <span>
                  {item.options.days === 0
                    ? t("noExpiry")
                    : `${item.options.days} ${t("daysUnit")}`}
                </span>
                <span>
                  {item.options.downloads === 0
                    ? t("unlimited")
                    : item.options.downloads === 1
                      ? t("downloadOne")
                      : t("downloadsCount", { count: item.options.downloads })}
                </span>
              </div>
              {item.status === "uploading" && (
                <div
                  className="bar"
                  role="progressbar"
                  aria-label={item.name}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={percent}
                  aria-valuetext={progressText ?? statusText}
                >
                  <span style={{ width: `${percent}%` }} />
                </div>
              )}
              {item.error && (
                <div className="error small" role="alert">
                  {t(`errors.${item.error}`)}
                </div>
              )}
            </li>
          );
        })}
        </ul>
      )}
      {hasActive && <p className="hint">{t("cancelHint")}</p>}
    </section>
  );
}
