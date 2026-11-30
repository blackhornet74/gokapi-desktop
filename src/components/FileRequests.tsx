import { useCallback, useEffect, useRef, useState } from "react";

import * as api from "../api";
import { expiryState } from "../expiry";
import { formatBytes } from "../i18n";
import type { ConnectionIdentity, FileRequest, FileRequestDraft } from "../types";
import FileRequestDialog from "./FileRequestDialog";

interface Props {
  identity: ConnectionIdentity;
  revision: number;
  t: (key: string, values?: Record<string, string | number>) => string;
  transitioning: boolean;
  onToast: (message: string) => void;
  onOpenPortal: () => void;
  onRequestsChanged: () => void;
}

function dateFromSeconds(seconds: number): Date | null {
  if (seconds <= 0) return null;
  const date = new Date(seconds * 1000);
  return Number.isNaN(date.getTime()) ? null : date;
}

function formatWhen(seconds: number): string {
  return dateFromSeconds(seconds)?.toLocaleString(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  }) ?? "";
}

function sortRequests(requests: FileRequest[]): FileRequest[] {
  return [...requests].sort(
    (left, right) =>
      right.creationDate - left.creationDate || right.id.localeCompare(left.id),
  );
}

export default function FileRequests({
  identity,
  revision,
  t,
  transitioning,
  onToast,
  onOpenPortal,
  onRequestsChanged,
}: Props) {
  const [requests, setRequests] = useState<FileRequest[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<FileRequest | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [dialogBusy, setDialogBusy] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const alive = useRef(true);
  const loadSequence = useRef(0);
  const mutationVersion = useRef(0);

  const serverUrl = identity.serverUrl;
  const connectionRevision = identity.connectionRevision;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const load = useCallback(async () => {
    const sequence = ++loadSequence.current;
    const version = mutationVersion.current;
    setLoading(true);
    try {
      const result = await api.listFileRequests({
        serverUrl,
        connectionRevision,
      });
      if (!alive.current || sequence !== loadSequence.current) return;
      // A save or delete completed while this list was in flight; its result
      // is newer than the response.
      if (version !== mutationVersion.current) return;
      setRequests(sortRequests(result));
      setError(null);
    } catch (failure) {
      if (!alive.current || sequence !== loadSequence.current) return;
      if (version !== mutationVersion.current) return;
      setError(api.errorCode(failure));
    } finally {
      if (alive.current && sequence === loadSequence.current) setLoading(false);
    }
  }, [serverUrl, connectionRevision]);

  useEffect(() => {
    void load();
  }, [load, revision]);

  const permissionDenied = error === "unauthorized" || error === "forbidden";

  function openNew() {
    setEditing(null);
    setDialogError(null);
    setDialogOpen(true);
  }

  function openEdit(request: FileRequest) {
    setEditing(request);
    setDialogError(null);
    setDialogOpen(true);
  }

  function closeDialog() {
    if (dialogBusy) return;
    setDialogOpen(false);
    setEditing(null);
    setDialogError(null);
  }

  async function save(draft: FileRequestDraft) {
    setDialogBusy(true);
    setDialogError(null);
    try {
      const saved = await api.saveFileRequest(identity, draft);
      if (!alive.current) return;
      mutationVersion.current += 1;
      setRequests((current) =>
        sortRequests([
          saved,
          ...current.filter((request) => request.id !== saved.id),
        ]),
      );
      setDialogOpen(false);
      setEditing(null);
      setError(null);
      onToast(t("fileRequestSaved"));
    } catch (failure) {
      if (alive.current) setDialogError(t(`errors.${api.errorCode(failure)}`));
    } finally {
      if (alive.current) setDialogBusy(false);
    }
  }

  async function remove(request: FileRequest) {
    const name = request.name || t("fileRequestNamePlaceholder");
    if (
      !window.confirm(t("fileRequestDeleteConfirm", { name })) ||
      !alive.current
    ) {
      return;
    }
    setDeleting(request.id);
    try {
      await api.deleteFileRequest(identity, request.id);
      if (!alive.current) return;
      mutationVersion.current += 1;
      setRequests((current) =>
        current.filter((candidate) => candidate.id !== request.id),
      );
      onToast(t("fileRequestDeleted"));
      onRequestsChanged();
    } catch (failure) {
      if (alive.current) onToast(t(`errors.${api.errorCode(failure)}`));
    } finally {
      if (alive.current) setDeleting(null);
    }
  }

  async function copyLink(request: FileRequest) {
    if (!request.publicUrl) return;
    try {
      const copied = await api.copyText(request.publicUrl, () => alive.current);
      if (copied && alive.current) onToast(t("copied"));
    } catch (failure) {
      if (alive.current) onToast(t(`errors.${api.errorCode(failure)}`));
    }
  }

  async function openLink(request: FileRequest) {
    if (!request.publicUrl) return;
    try {
      await api.openPublicUrl(request.publicUrl);
    } catch (failure) {
      if (alive.current) onToast(t(`errors.${api.errorCode(failure)}`));
    }
  }

  return (
    <section
      className="ledger-panel requests-panel"
      aria-label={t("fileRequestsTitle")}
      aria-busy={loading}
    >
      <div className="panel-head requests-head">
        <div>
          <h2>{t("fileRequestsTitle")}</h2>
          <p className="hint">{t("fileRequestsHint")}</p>
        </div>
        <div className="row tight">
          <span className="count">{requests.length}</span>
          <button
            className="link small"
            onClick={() => void load()}
            disabled={loading || transitioning}
          >
            {loading ? t("syncing") : t("refresh")}
          </button>
          <button
            className="primary small"
            onClick={openNew}
            disabled={
              loading || transitioning || permissionDenied || dialogOpen
            }
          >
            {t("fileRequestNew")}
          </button>
        </div>
      </div>

      {error && (
        <div className="notice warn requests-notice" role="status">
          <strong>
            {permissionDenied
              ? t("fileRequestPermission")
              : t("fileRequestLoadFailed")}
          </strong>
          <span>
            {permissionDenied
              ? t("fileRequestPermissionHint")
              : t(`errors.${error}`)}
          </span>
          {permissionDenied && (
            <button className="link small" onClick={onOpenPortal}>
              {t("openPortal")}
            </button>
          )}
        </div>
      )}

      {requests.length === 0 ? (
        !error && (
          <div className="history-empty">
            {loading ? (
              <p className="muted">{t("loading")}</p>
            ) : (
              <>
                <p className="muted">{t("fileRequestEmpty")}</p>
                <p className="hint">{t("fileRequestEmptyHint")}</p>
                {!permissionDenied && (
                  <button className="link small" onClick={openNew}>
                    {t("fileRequestNew")}
                  </button>
                )}
              </>
            )}
          </div>
        )
      ) : (
        <ul className="requests">
          {requests.map((request) => {
            const expiryIso =
              dateFromSeconds(request.expiry)?.toISOString() ?? null;
            const expiry = expiryState(expiryIso);
            const expiryLabel =
              expiry === "none"
                ? t("noExpiry")
                : t("expires", { time: formatWhen(request.expiry) });
            const expiryClass =
              expiry === "soon"
                ? "expiry-soon"
                : expiry === "expired"
                  ? "expiry-expired"
                  : "";
            const filesLabel =
              request.maxFiles > 0
                ? t("fileRequestFilesOf", {
                    count: request.uploadedFiles,
                    max: request.maxFiles,
                  })
                : t("fileRequestFiles", { count: request.uploadedFiles });
            const sizeLabel =
              request.maxSize > 0
                ? t("fileRequestSizeLimit", {
                    size: formatBytes(request.maxSize * 1024 * 1024),
                  })
                : t("fileRequestNoSizeLimit");
            const lastUpload =
              request.lastUpload > 0
                ? t("fileRequestLastUpload", {
                    time: formatWhen(request.lastUpload),
                  })
                : t("fileRequestNoUploads");
            return (
              <li key={request.id} className="request-item">
                <div className="request-line">
                  <span className="request-name">
                    {request.name || t("fileRequestNamePlaceholder")}
                  </span>
                  <button
                    className="link small"
                    onClick={() => openEdit(request)}
                    disabled={transitioning || deleting === request.id}
                  >
                    {t("fileRequestEdit")}
                  </button>
                </div>
                {request.notes && (
                  <p className="request-notes">{request.notes}</p>
                )}
                <div className="request-meta">
                  <span>{filesLabel}</span>
                  <span>{sizeLabel}</span>
                  <span>{t("fileRequestTotalSize", {
                    size: formatBytes(request.totalFileSize),
                  })}</span>
                  <span>{lastUpload}</span>
                  <span className={expiryClass}>{expiryLabel}</span>
                </div>
                <div className="request-actions">
                  {request.publicUrl ? (
                    <>
                      <button
                        className="link small"
                        onClick={() => void copyLink(request)}
                        disabled={transitioning || deleting === request.id}
                      >
                        {t("fileRequestCopyLink")}
                      </button>
                      <button
                        className="link small"
                        onClick={() => void openLink(request)}
                        disabled={transitioning || deleting === request.id}
                      >
                        {t("fileRequestOpen")}
                      </button>
                    </>
                  ) : (
                    <span className="hint">{t("fileRequestLinkUnavailable")}</span>
                  )}
                  <button
                    className="link small danger"
                    onClick={() => void remove(request)}
                    disabled={transitioning || deleting === request.id}
                  >
                    {deleting === request.id
                      ? t("fileRequestDeleting")
                      : t("fileRequestDelete")}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {dialogOpen && (
        <FileRequestDialog
          key={editing?.id ?? "new"}
          request={editing}
          busy={dialogBusy}
          error={dialogError}
          t={t}
          onSave={(draft) => void save(draft)}
          onClose={closeDialog}
        />
      )}
    </section>
  );
}
