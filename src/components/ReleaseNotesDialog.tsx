import { useRef, type ReactNode } from "react";

import { useDialogFocus } from "../dialogFocus";
import type { PendingReleaseNotes } from "../updateNotes";

interface Props {
  release: PendingReleaseNotes;
  t: (key: string, values?: Record<string, string | number>) => string;
  onClose: () => void;
}

function notesBody(notes: string): ReactNode[] {
  const body: ReactNode[] = [];
  let bullets: string[] = [];
  const flush = () => {
    if (!bullets.length) return;
    body.push(
      <ul key={`list-${body.length}`}>
        {bullets.map((text, index) => <li key={index}>{text}</li>)}
      </ul>,
    );
    bullets = [];
  };
  notes.split(/\r?\n/).forEach((line, index) => {
    const value = line.trim();
    if (!value) {
      flush();
      return;
    }
    if (value.startsWith("- ")) {
      bullets.push(value.slice(2));
      return;
    }
    flush();
    if (value.startsWith("### ")) body.push(<h3 key={index}>{value.slice(4)}</h3>);
    else body.push(<p key={index}>{value.replace(/^## /, "")}</p>);
  });
  flush();
  return body;
}

export default function ReleaseNotesDialog({ release, t, onClose }: Props) {
  const modalRef = useRef<HTMLDivElement>(null);
  useDialogFocus(modalRef, onClose);

  return (
    <div className="overlay">
      <div
        className="modal release-notes"
        role="dialog"
        aria-modal="true"
        aria-labelledby="release-notes-title"
        ref={modalRef}
        tabIndex={-1}
      >
        <h2 id="release-notes-title">{t("releaseNotesTitle", { version: release.version })}</h2>
        <div className="release-notes-body">{notesBody(release.notes)}</div>
        <div className="row end">
          <button className="primary" data-autofocus onClick={onClose}>
            {t("close")}
          </button>
        </div>
      </div>
    </div>
  );
}
