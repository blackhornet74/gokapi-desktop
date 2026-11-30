import { useRef, useState } from "react";

import { useDialogFocus } from "../dialogFocus";
import { clampUploadLimit } from "../numbers";
import type { FileRequest, FileRequestDraft } from "../types";

interface Props {
  request: FileRequest | null;
  busy: boolean;
  error: string | null;
  t: (key: string, values?: Record<string, string | number>) => string;
  onSave: (draft: FileRequestDraft) => void;
  onClose: () => void;
}

function toLocalInput(seconds: number): string {
  if (!seconds) return "";
  const date = new Date(seconds * 1000);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function fromLocalInput(value: string): number {
  if (!value) return 0;
  const time = new Date(value).getTime();
  return Number.isFinite(time) && time > 0 ? Math.floor(time / 1000) : 0;
}

function defaultExpiry(): string {
  return toLocalInput(Math.floor((Date.now() + 14 * 24 * 60 * 60 * 1000) / 1000));
}

export default function FileRequestDialog({
  request,
  busy,
  error,
  t,
  onSave,
  onClose,
}: Props) {
  const [name, setName] = useState(request?.name ?? "");
  const [notes, setNotes] = useState(request?.notes ?? "");
  const [expiry, setExpiry] = useState(
    request ? toLocalInput(request.expiry) : defaultExpiry(),
  );
  const [maxFiles, setMaxFiles] = useState(request?.maxFiles ?? 0);
  const [maxSize, setMaxSize] = useState(request?.maxSize ?? 0);
  const [validation, setValidation] = useState<string | null>(null);
  const modalRef = useRef<HTMLDivElement>(null);

  useDialogFocus(modalRef, () => {
    if (!busy) onClose();
  });

  function save() {
    const expirySeconds = fromLocalInput(expiry);
    if (expirySeconds > 0 && expirySeconds <= Math.floor(Date.now() / 1000)) {
      setValidation(t("fileRequestExpiryPast"));
      return;
    }
    setValidation(null);
    onSave({
      id: request?.id ?? null,
      name: name.trim(),
      notes: notes.trim(),
      expiry: expirySeconds,
      maxFiles: clampUploadLimit(maxFiles),
      maxSize: clampUploadLimit(maxSize),
    });
  }

  const notice = validation ?? error;

  return (
    <div className="overlay">
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="file-request-title"
        ref={modalRef}
        tabIndex={-1}
      >
        <div className="panel-head">
          <h2 id="file-request-title">
            {request ? t("fileRequestEditTitle") : t("fileRequestCreateTitle")}
          </h2>
          <button className="small" onClick={onClose} disabled={busy}>
            {t("close")}
          </button>
        </div>

        <label>
          {t("fileRequestName")}
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={t("fileRequestNamePlaceholder")}
            maxLength={200}
            disabled={busy}
            data-autofocus
          />
        </label>

        <label>
          {t("fileRequestNotes")}
          <textarea
            value={notes}
            onChange={(event) => setNotes(event.target.value)}
            placeholder={t("fileRequestNotesPlaceholder")}
            maxLength={2000}
            rows={3}
            disabled={busy}
          />
        </label>

        <label>
          {t("fileRequestExpiry")}
          <input
            type="datetime-local"
            value={expiry}
            onChange={(event) => setExpiry(event.target.value)}
            disabled={busy}
          />
          <span className="hint">{t("fileRequestExpiryHint")}</span>
        </label>

        <div className="grid two">
          <label>
            {t("fileRequestMaxFiles")}
            <input
              type="number"
              min={0}
              max={100000}
              value={maxFiles}
              onChange={(event) => setMaxFiles(clampUploadLimit(event.target.value))}
              disabled={busy}
            />
            <span className="hint">{t("zeroUnlimited")}</span>
          </label>
          <label>
            {t("fileRequestMaxSize")}
            <input
              type="number"
              min={0}
              max={100000}
              value={maxSize}
              onChange={(event) => setMaxSize(clampUploadLimit(event.target.value))}
              disabled={busy}
            />
            <span className="hint">{t("zeroUnlimited")}</span>
          </label>
        </div>
        <p className="hint">{t("fileRequestLimitsHint")}</p>

        {notice && (
          <div className="notice error" role="alert">
            {notice}
          </div>
        )}

        <div className="row end">
          <button className="link" onClick={onClose} disabled={busy}>
            {t("cancel")}
          </button>
          <button className="primary" onClick={save} disabled={busy}>
            {busy ? t("fileRequestSaving") : t("save")}
          </button>
        </div>
      </div>
    </div>
  );
}
