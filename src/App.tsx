import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  isPermissionGranted,
  onAction,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import { enable as enableAutostart, disable as disableAutostart } from "@tauri-apps/plugin-autostart";
import { relaunch } from "@tauri-apps/plugin-process";
import { check as checkUpdate } from "@tauri-apps/plugin-updater";

import * as api from "./api";
import { translate } from "./i18n";
import { filterActivePaths } from "./dedupe";
import { suggestArchiveName } from "./archive";
import { connectionIdentity, currentHistory, sameIdentity } from "./history";
import { fileRequestUploadAlerts, firstDownloadAlerts, suggestedFileName } from "./downloads";
import { clampUploadLimit } from "./numbers";
import { sameServerUrl } from "./url";
import type {
  Bootstrap,
  ConnectionIdentity,
  DeleteResult,
  DownloadEvent,
  FileRequestUploadEvent,
  HistoryEntry,
  Language,
  ProgressEvent,
  Settings,
  UpdateStatus,
  UploadOptions,
} from "./types";
import Wizard from "./components/Wizard";
import SettingsDialog from "./components/SettingsDialog";
import DropZone from "./components/DropZone";
import UploadQueue, { type QueueItem } from "./components/UploadQueue";
import HistoryList from "./components/HistoryList";
import FileRequests from "./components/FileRequests";
import UpdateBanner from "./components/UpdateBanner";
import ReleaseNotesDialog from "./components/ReleaseNotesDialog";
import {
  savePendingReleaseNotes,
  takePendingReleaseNotes,
  type PendingReleaseNotes,
} from "./updateNotes";
import ArchiveDialog from "./components/ArchiveDialog";

type AvailableUpdate = NonNullable<Awaited<ReturnType<typeof checkUpdate>>>;

type UploadCandidate = {
  path: string;
  name: string;
  isFolder?: boolean;
  temporary?: boolean;
};

type ArchivePrompt = {
  items: UploadCandidate[];
  options: UploadOptions;
  suggestedName: string;
  identity: ConnectionIdentity;
};

function holdActions() {
  let release!: () => void;
  const done = new Promise<void>((resolve) => { release = resolve; });
  return { done, release };
}

const DOWNLOAD_POLL_MS = 30_000;
const UPDATE_CHECK_MS = 6 * 60 * 60 * 1000;
const UPDATE_FOCUS_MS = 30 * 60 * 1000;

export default function App() {
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [wizard, setWizard] = useState(false);
  const [view, setView] = useState<"dispatch" | "sent" | "requests">("dispatch");
  const [requestsRevision, setRequestsRevision] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [queue, setQueue] = useState<QueueItem[]>([]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [toast, setToast] = useState<string | null>(null);
  const [update, setUpdate] = useState<UpdateStatus>({ kind: "idle" });
  const [releaseNotes, setReleaseNotes] = useState<PendingReleaseNotes | null>(null);
  const [days, setDays] = useState(5);
  const [downloads, setDownloads] = useState(0);
  const [password, setPassword] = useState("");
  const [archivePrompt, setArchivePrompt] = useState<ArchivePrompt | null>(null);
  const [archiveBusy, setArchiveBusy] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [logsAvailable, setLogsAvailable] = useState(true);
  const [syncWarning, setSyncWarning] = useState<string | null>(null);
  const [historyDurable, setHistoryDurable] = useState(false);
  const [transitioning, setTransitioning] = useState(false);

  const queueRef = useRef<QueueItem[]>([]);
  const runningRef = useRef<symbol | null>(null);
  const cancelledRef = useRef(false);
  const currentRef = useRef<{ key: string; uploadId: string } | null>(null);
  const availableRef = useRef<AvailableUpdate | null>(null);
  const updateCheckedAt = useRef(0);
  const updateBusy = useRef(false);
  const updateInstalling = useRef(false);
  const updateDismissed = useRef<{ version: string; at: number } | null>(null);
  const releaseNotesVersion = useRef<string | null>(null);
  const syncInFlight = useRef<symbol | null>(null);
  const syncQueued = useRef(false);
  const historyRevision = useRef(0);
  const historyRef = useRef<HistoryEntry[]>([]);
  const notifiedDownloads = useRef<Set<string>>(new Set());
  const notifiedUploads = useRef<Set<string>>(new Set());
  const downloadEligibility = useRef<Map<string, boolean>>(new Map());
  const bootRef = useRef<Bootstrap | null>(null);
  const loadSequence = useRef(0);
  const awaitingBootstrap = useRef<ReturnType<typeof holdActions> | null>(null);
  const actionSequence = useRef(0);
  const transition = useRef<Promise<void> | null>(null);
  const toastTimer = useRef<number | undefined>(undefined);

  const actionIdentity = useCallback(() => (
    transition.current || awaitingBootstrap.current ? null : connectionIdentity(bootRef.current)
  ), []);
  const isCurrent = useCallback((identity: ConnectionIdentity, sequence = actionSequence.current) => (
    sequence === actionSequence.current && sameIdentity(identity, actionIdentity())
  ), [actionIdentity]);

  const language: Language = boot?.settings.language === "it" ? "it" : "en";
  const refreshSeconds = boot?.settings.refreshSeconds ?? 60;
  const t = useCallback(
    (key: string, values?: Record<string, string | number>) => translate(language, key, values),
    [language],
  );

  const showToast = useCallback((message: string) => {
    window.clearTimeout(toastTimer.current);
    setToast(message);
    toastTimer.current = window.setTimeout(() => setToast(null), 3200);
  }, []);

  const applyHistory = useCallback((result: DeleteResult, identity: ConnectionIdentity) => {
    if (result.stale || !sameIdentity(identity, result.identity) || !result.history ||
        result.historyRevision === null || result.historyRevision < historyRevision.current ||
        result.history.some((row) => !sameIdentity(row, identity))) return false;
    historyRevision.current = result.historyRevision;
    historyRef.current = result.history;
    for (const entry of result.history) {
      if (!downloadEligibility.current.has(entry.id)) {
        downloadEligibility.current.set(entry.id, (entry.downloads ?? 0) === 0);
      }
    }
    setHistory(result.history);
    setHistoryDurable(result.historyDurable === true);
    return true;
  }, []);

  const refreshHistory = useCallback(
    async (manual = false) => {
      if (!api.isDesktop) return;
      const identity = actionIdentity();
      if (!identity) return;
      const sequence = actionSequence.current;
      if (syncInFlight.current) {
        syncQueued.current = true;
        return;
      }
      const request = Symbol();
      syncInFlight.current = request;
      setSyncing(true);
      try {
        const result = await api.syncHistory(identity);
        if (!isCurrent(identity, sequence) || !sameIdentity(identity, result.identity)) return;
        if (!applyHistory(result, identity)) {
          syncQueued.current = true;
          return;
        }
        setLogsAvailable(result.logsAvailable ?? true);
        setSyncWarning(null);
      } catch (error) {
        if (!isCurrent(identity, sequence)) return;
        const code = api.errorCode(error);
        const warning = code === "unauthorized" || code === "forbidden"
          ? "syncWarning" : "syncUnavailable";
        setSyncWarning(warning);
        if (manual) showToast(t(warning));
      } finally {
        if (syncInFlight.current === request) {
          syncInFlight.current = null;
          setSyncing(false);
          if (syncQueued.current) {
            syncQueued.current = false;
            window.setTimeout(() => {
              if (isCurrent(identity, sequence)) void refreshHistory(false);
            }, 0);
          }
        }
      }
    },
    [actionIdentity, applyHistory, isCurrent, showToast, t],
  );

  const applyView = useCallback((data: Bootstrap) => {
    const previous = connectionIdentity(bootRef.current);
    const changed = !sameIdentity(previous, connectionIdentity(data));
    bootRef.current = data;
    setBoot(data);
    const nextHistory = currentHistory(data.history, connectionIdentity(data));
    historyRef.current = nextHistory;
    setHistory(nextHistory);
    setHistoryDurable(data.historyDurable);
    if (changed) {
      downloadEligibility.current.clear();
      notifiedDownloads.current.clear();
      notifiedUploads.current.clear();
      setLogsAvailable(true);
      setSyncWarning(null);
      setDownloadingId(null);
      if (previous) {
        runningRef.current = null;
        currentRef.current = null;
        queueRef.current = queueRef.current.map((item) => {
          if (!sameIdentity(item.identity, previous) || !["queued", "uploading"].includes(item.status)) return item;
          if (item.status === "queued" && item.temporary) void api.discardTemp(item.path);
          return { ...item, status: "stale", error: "stale_connection" };
        });
        setQueue([...queueRef.current]);
        setArchivePrompt(null);
        setPassword("");
      }
    }
    for (const entry of nextHistory) {
      if (!downloadEligibility.current.has(entry.id)) {
        downloadEligibility.current.set(entry.id, (entry.downloads ?? 0) === 0);
      }
    }
    historyRevision.current = data.historyRevision;
    setDays(data.settings.days);
    setDownloads(data.settings.downloads);
    setWizard(!data.keyPresent || !data.settings.serverUrl);
  }, []);

  const load = useCallback(async () => {
    const sequence = ++loadSequence.current;
    const pending = awaitingBootstrap.current ?? holdActions();
    awaitingBootstrap.current = pending;
    try {
      const data = await api.bootstrap();
      if (sequence !== loadSequence.current) return null;
      applyView(data);
      awaitingBootstrap.current = null;
      pending.release();
      setFatal(null);
      return data;
    } catch {
      if (sequence === loadSequence.current) setFatal("unknown");
      return null;
    }
  }, [applyView]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (transitioning || !boot?.keyPresent || !boot.settings.serverUrl) return;
    void refreshHistory(false);
  }, [boot, refreshHistory, transitioning]);

  useEffect(() => {
    if (!boot?.keyPresent || !boot.settings.serverUrl || !api.isDesktop) return;
    if (refreshSeconds <= 0) return;
    const timer = window.setInterval(() => {
      void refreshHistory(false);
    }, refreshSeconds * 1000);
    return () => window.clearInterval(timer);
  }, [boot, refreshHistory, refreshSeconds]);

  useEffect(() => {
    if (!api.isDesktop) return;
    let disposed = false;
    let listener: Awaited<ReturnType<typeof onAction>> | undefined;
    void onAction((event) => {
      if (disposed || event.actionId !== "tap") return;
      void api.showMainWindow().catch(() => {});
    })
      .then((registered) => {
        if (disposed) void registered.unregister();
        else listener = registered;
      })
      .catch(() => {
        /* clicking the notification is optional */
      });
    return () => {
      disposed = true;
      if (listener) void listener.unregister();
    };
  }, []);

  useEffect(() => {
    if (!api.isDesktop) return;
    const unlisten = listen<ProgressEvent>("upload-progress", (event) => {
      const { id, identity, sent, total } = event.payload;
      if (!isCurrent(identity)) return;
      queueRef.current = queueRef.current.map((item) =>
        item.key === id && item.status === "uploading" && sameIdentity(item.identity, identity)
          ? { ...item, sent, total } : item,
      );
      setQueue([...queueRef.current]);
    });
    return () => {
      void unlisten.then((off) => off());
    };
  }, [isCurrent]);

  const patch = useCallback((key: string, values: Partial<QueueItem>) => {
    queueRef.current = queueRef.current.map((item) =>
      item.key === key ? { ...item, ...values } : item,
    );
    setQueue([...queueRef.current]);
  }, []);

  const deliverNotification = useCallback(async (
    identity: ConnectionIdentity,
    sequence: number,
    title: string,
    body: string,
  ) => {
    if (!api.isDesktop || !isCurrent(identity, sequence)) return;
    try {
      let granted = await isPermissionGranted();
      if (!isCurrent(identity, sequence)) return;
      if (!granted) granted = (await requestPermission()) === "granted";
      if (!granted || !isCurrent(identity, sequence)) return;
      await sendNotification({ title, body });
    } catch {
      /* notifications are optional */
    }
  }, [isCurrent]);

  const notify = useCallback(async (count: number, identity: ConnectionIdentity, sequence: number) => {
    await deliverNotification(
      identity,
      sequence,
      translate(language, "notifyDoneTitle"),
      translate(language, "notifyDoneBody", { count }),
    );
  }, [deliverNotification, language]);

  const notifyDownload = useCallback(async (event: DownloadEvent, identity: ConnectionIdentity) => {
    const ip = event.ip?.trim();
    await deliverNotification(
      identity,
      actionSequence.current,
      translate(language, "notifyDownloadTitle"),
      translate(language, ip ? "notifyDownloadBody" : "notifyDownloadNoIp", {
        name: event.name,
        ip: ip ?? "",
      }),
    );
  }, [deliverNotification, language]);

  const notifyFileRequestUpload = useCallback(async (
    event: FileRequestUploadEvent,
    identity: ConnectionIdentity,
  ) => {
    await deliverNotification(
      identity,
      actionSequence.current,
      translate(language, "notifyFileRequestTitle"),
      translate(language, "notifyFileRequestBody", {
        name: event.name,
        request: event.requestName,
      }),
    );
  }, [deliverNotification, language]);

  useEffect(() => {
    if (!api.isDesktop || !boot?.keyPresent || !boot.settings.serverUrl) return;
    const identity = connectionIdentity(boot);
    if (!identity) return;
    const currentIdentity: ConnectionIdentity = identity;
    let cancelled = false;
    let timer: number | undefined;
    let cursor: number | null = null;
    let warned = false;

    function schedule() {
      if (!cancelled) timer = window.setTimeout(() => void poll(), DOWNLOAD_POLL_MS);
    }

    async function poll() {
      if (cancelled || !isCurrent(currentIdentity)) return;
      try {
        const result = await api.pollDownloads(currentIdentity, cursor ?? 0);
        if (cancelled || !isCurrent(currentIdentity)) return;
        if (cursor === null) {
          // The first response only establishes the server-side cursor;
          // downloads that happened before the app started are not new.
          cursor = result.cursor > 0 ? result.cursor : Math.floor(Date.now() / 1000);
        } else {
          cursor = Math.max(cursor, result.cursor);
          const alerts = firstDownloadAlerts(
            historyRef.current,
            downloadEligibility.current,
            result.events,
            notifiedDownloads.current,
          );
          for (const event of alerts) {
            if (!isCurrent(currentIdentity)) return;
            await notifyDownload(event, currentIdentity);
          }
          const uploads = fileRequestUploadAlerts(
            result.fileRequestUploads ?? [],
            notifiedUploads.current,
          );
          for (const upload of uploads) {
            if (!isCurrent(currentIdentity)) return;
            await notifyFileRequestUpload(upload, currentIdentity);
          }
          if (uploads.length > 0 && isCurrent(currentIdentity)) {
            setRequestsRevision((value) => value + 1);
          }
        }
        schedule();
      } catch (error) {
        if (cancelled || !isCurrent(currentIdentity)) return;
        const code = api.errorCode(error);
        if (code === "unauthorized" || code === "forbidden") {
          if (!warned) {
            warned = true;
            showToast(t("downloadAlertsPermission"));
          }
          return;
        }
        schedule();
      }
    }

    void poll();
    return () => {
      cancelled = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [boot, isCurrent, notifyDownload, notifyFileRequestUpload, showToast, t]);

  const runQueue = useCallback(async () => {
    if (runningRef.current || !actionIdentity()) return;
    const runner = Symbol();
    runningRef.current = runner;
    cancelledRef.current = false;
    let batch: { identity: ConnectionIdentity; links: string[] } | null = null;
    for (;;) {
      if (transition.current) await transition.current;
      if (awaitingBootstrap.current) await awaitingBootstrap.current.done;
      if (runningRef.current !== runner) return;
      if (!actionIdentity()) break;
      if (cancelledRef.current) break;
      const next = queueRef.current.find((item) => item.status === "queued");
      if (!next) break;
      if (!isCurrent(next.identity)) {
        patch(next.key, { status: "stale", error: "stale_connection" });
        if (next.temporary) void api.discardTemp(next.path);
        continue;
      }
      if (!batch || !sameIdentity(batch.identity, next.identity)) {
        batch = { identity: next.identity, links: [] };
      }
      patch(next.key, { status: "uploading", sent: 0 });
      currentRef.current = { key: next.key, uploadId: next.key };
      try {
        const result = await api.uploadFile({
          id: next.key,
          path: next.path,
          name: next.name,
          isFolder: next.isFolder,
          temporary: Boolean(next.temporary),
          identity: next.identity,
          options: next.options,
        });
        if (transition.current) await transition.current;
        if (awaitingBootstrap.current) await awaitingBootstrap.current.done;
        if (runningRef.current !== runner) return;
        if (!isCurrent(next.identity)) continue;
        if (result.stale || !sameIdentity(next.identity, result.identity)) {
          patch(next.key, { status: "stale", error: "stale_connection" });
        } else {
          const entry = result.entry;
          if (entry && sameIdentity(entry, next.identity)) {
            patch(next.key, { status: "done", sent: next.size ?? 0 });
            batch.links.push(entry.url);
            applyHistory(result, next.identity);
          } else {
            patch(next.key, { status: "failed", error: "invalid_response" });
          }
        }
      } catch (error) {
        if (next.temporary) void api.discardTemp(next.path);
        if (transition.current) await transition.current;
        if (awaitingBootstrap.current) await awaitingBootstrap.current.done;
        if (runningRef.current !== runner) return;
        if (!isCurrent(next.identity)) continue;
        const code = api.errorCode(error);
        patch(next.key, {
          status: code === "cancelled" ? "cancelled" : "failed",
          error: code,
        });
        // The request may have reached the server even if the response was
        // lost or rejected locally. Reconcile the current connection instead
        // of assuming the share does not exist.
        void refreshHistory(false);
      }
    }
    runningRef.current = null;
    currentRef.current = null;
    if (batch?.links.length && isCurrent(batch.identity)) {
      const { identity, links } = batch;
      const sequence = actionSequence.current;
      const canCopy = () => isCurrent(identity, sequence);
      void refreshHistory(false);
      try {
        const copied = await api.copyText(links.join("\n"), canCopy);
        if (!copied) return;
        if (canCopy()) {
          showToast(t("copied") + (links.length > 1 ? ` (${links.length})` : ""));
        }
      } catch (error) {
        if (canCopy()) showToast(t(`errors.${api.errorCode(error)}`));
      }
      void notify(links.length, identity, sequence);
    }
  }, [actionIdentity, applyHistory, isCurrent, notify, patch, refreshHistory, showToast, t]);

  useEffect(() => {
    if (!transitioning && boot?.keyPresent) void runQueue();
  }, [boot, runQueue, transitioning]);

  const enqueue = useCallback(
    (items: UploadCandidate[], options: UploadOptions, identity: ConnectionIdentity) => {
      if (!isCurrent(identity)) return;
      const unique = items.filter(
        (item, index) => items.findIndex((candidate) => candidate.path === item.path) === index,
      );
      const allowed = new Set(filterActivePaths(queueRef.current, unique.map((item) => item.path)));
      const accepted = unique.filter((item) => allowed.has(item.path));
      if (!accepted.length) return;
      const created: QueueItem[] = accepted.map((item) => ({
        key: crypto.randomUUID(),
        path: item.path,
        name: item.name,
        isFolder: Boolean(item.isFolder),
        temporary: Boolean(item.temporary),
        status: "queued",
        identity,
        options,
        sent: 0,
        size: undefined,
      }));
      queueRef.current = [...queueRef.current, ...created];
      setQueue([...queueRef.current]);
      void runQueue();
    },
    [isCurrent, runQueue],
  );

  const requestUploadFor = useCallback(
    (items: UploadCandidate[], options: UploadOptions, identity: ConnectionIdentity, sequence = actionSequence.current) => {
      if (!isCurrent(identity, sequence)) {
        for (const item of items) if (item.temporary) void api.discardTemp(item.path);
        return;
      }
      const unique = items.filter(
        (item, index) => items.findIndex((candidate) => candidate.path === item.path) === index,
      );
      const allowed = new Set(filterActivePaths(queueRef.current, unique.map((item) => item.path)));
      const fresh = unique.filter((item) => allowed.has(item.path));
      if (!fresh.length) return;
      if (fresh.length === 1) {
        enqueue(fresh, options, identity);
        setPassword("");
        return;
      }
      setArchivePrompt({
        items: fresh,
        options,
        suggestedName: suggestArchiveName(fresh.map((item) => item.path)),
        identity,
      });
    },
    [enqueue, isCurrent],
  );

  const requestUpload = useCallback(
    (items: UploadCandidate[], options: UploadOptions) => {
      const identity = actionIdentity();
      if (identity) requestUploadFor(items, options, identity);
    },
    [actionIdentity, requestUploadFor],
  );


  const currentOptions = (): UploadOptions => ({ days, downloads, password });

  const pickFiles = useCallback(async () => {
    if (!api.isDesktop) return;
    const identity = actionIdentity();
    if (!identity) return;
    const sequence = actionSequence.current;
    try {
      const selection = await openDialog({
        multiple: true,
        directory: false,
        title: t("chooseFiles"),
      });
      if (!selection) return;
      const paths = Array.isArray(selection) ? selection : [selection];
      requestUploadFor(
        paths.map((path) => ({ path, name: path.split(/[\\/]/).pop() || path })),
        currentOptions(),
        identity,
        sequence,
      );
    } catch {
      if (isCurrent(identity, sequence)) showToast(t("pickFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [actionIdentity, isCurrent, requestUploadFor, days, downloads, password, showToast, t]);

  const pickFolder = useCallback(async () => {
    if (!api.isDesktop) return;
    const identity = actionIdentity();
    if (!identity) return;
    const sequence = actionSequence.current;
    try {
      const selection = await openDialog({
        multiple: false,
        directory: true,
        title: t("chooseFolder"),
      });
      if (!selection || Array.isArray(selection)) return;
      requestUploadFor(
        [
          {
            path: selection,
            name: selection.split(/[\\/]/).filter(Boolean).pop() || selection,
            isFolder: true,
          },
        ],
        currentOptions(),
        identity,
        sequence,
      );
    } catch {
      if (isCurrent(identity, sequence)) showToast(t("pickFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [actionIdentity, isCurrent, requestUploadFor, days, downloads, password, showToast, t]);

  useEffect(() => {
    if (!api.isDesktop) return;
    const unlisten = listen("tray-upload", () => {
      void pickFiles();
    });
    return () => {
      void unlisten.then((off) => off());
    };
  }, [pickFiles]);

  const pasteFromClipboard = useCallback(async () => {
    const identity = actionIdentity();
    if (!identity) return;
    const sequence = actionSequence.current;
    try {
      const image = await api.pasteImage();
      if (!image) {
        if (isCurrent(identity, sequence)) showToast(t("pasteEmpty"));
        return;
      }
      requestUploadFor(
        [{ path: image.path, name: image.name, temporary: true }],
        currentOptions(),
        identity,
        sequence,
      );
    } catch {
      if (isCurrent(identity, sequence)) showToast(t("pasteFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [actionIdentity, isCurrent, requestUploadFor, days, downloads, password, showToast, t]);

  const pasteTextFromClipboard = useCallback(async () => {
    const identity = actionIdentity();
    if (!identity) return;
    const sequence = actionSequence.current;
    try {
      const text = await api.pasteText();
      if (!text) {
        if (isCurrent(identity, sequence)) showToast(t("pasteTextEmpty"));
        return;
      }
      requestUploadFor(
        [{ path: text.path, name: text.name, temporary: true }],
        currentOptions(),
        identity,
        sequence,
      );
    } catch (error) {
      if (!isCurrent(identity, sequence)) return;
      const code = api.errorCode(error);
      showToast(t(code === "clipboard_too_large" ? "pasteTextTooLarge" : "pasteTextFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [actionIdentity, isCurrent, requestUploadFor, days, downloads, password, showToast, t]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const mod = event.ctrlKey || event.metaKey;
      const key = event.key.toLowerCase();
      const busy = settingsOpen || archivePrompt || wizard || transitioning || !boot?.keyPresent;
      if (event.key === "F5" || (mod && key === "r")) {
        event.preventDefault();
        if (!event.repeat && !busy) void refreshHistory(true);
        return;
      }
      if (mod && key === "o") {
        event.preventDefault();
        if (!event.repeat && !busy) void pickFiles();
        return;
      }
      if (mod && event.key === ",") {
        event.preventDefault();
        if (!event.repeat && !busy) setSettingsOpen(true);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [archivePrompt, boot, pickFiles, refreshHistory, settingsOpen, transitioning, wizard]);

  const cancelAll = useCallback(() => {
    if (!actionIdentity()) return;
    cancelledRef.current = true;
    const queuedTemporary = queueRef.current
      .filter((item) => item.status === "queued" && item.temporary)
      .map((item) => item.path);
    queueRef.current = queueRef.current.map((item) =>
      item.status === "queued" ? { ...item, status: "cancelled" } : item,
    );
    setQueue([...queueRef.current]);
    for (const path of queuedTemporary) {
      void api.discardTemp(path);
    }
    if (currentRef.current) {
      void api.cancelUpload(currentRef.current.uploadId);
    }
  }, [actionIdentity]);

  const clearFinished = useCallback(() => {
    if (!actionIdentity()) return;
    queueRef.current = queueRef.current.filter(
      (item) => item.status === "queued" || item.status === "uploading",
    );
    setQueue([...queueRef.current]);
  }, [actionIdentity]);

  const copyLink = useCallback(
    async (entry: HistoryEntry) => {
      const sequence = actionSequence.current;
      const canCopy = () => isCurrent(entry, sequence);
      try {
        if (await api.copyText(entry.url, canCopy) && canCopy()) showToast(t("copied"));
      } catch (error) {
        if (canCopy()) showToast(t(`errors.${api.errorCode(error)}`));
      }
    },
    [isCurrent, showToast, t],
  );

  const downloadLink = useCallback(
    async (entry: HistoryEntry) => {
      const sequence = actionSequence.current;
      if (!isCurrent(entry, sequence)) return;
      try {
        const destination = await api.chooseDownloadPath(
          suggestedFileName(entry.name, "download"),
          t("saveFileTitle"),
        );
        if (!destination || !isCurrent(entry, sequence)) return;
        setDownloadingId(entry.id);
        try {
          await api.downloadRemote(
            {
              serverUrl: entry.serverUrl,
              connectionRevision: entry.connectionRevision,
            },
            entry.id,
            destination,
          );
          if (isCurrent(entry, sequence)) {
            showToast(t("downloadedTo", { path: destination }));
          }
        } finally {
          if (isCurrent(entry, sequence)) setDownloadingId(null);
        }
      } catch (error) {
        if (isCurrent(entry, sequence)) {
          showToast(t(`errors.${api.errorCode(error)}`));
        }
      }
    },
    [isCurrent, showToast, t],
  );

  const deleteRemote = useCallback(
    async (entry: HistoryEntry) => {
      const { id, name, serverUrl, connectionRevision } = entry;
      const identity = { serverUrl, connectionRevision };
      const sequence = actionSequence.current;
      if (!isCurrent(identity, sequence)) return;
      if (!(await window.confirm(t("deleteConfirm", { name }))) || !isCurrent(identity, sequence)) return;
      try {
        const result = await api.deleteRemote(id, identity);
        if (isCurrent(identity, sequence) && !result.stale && sameIdentity(identity, result.identity)) {
          applyHistory(result, identity);
          showToast(t("deletedFromServer"));
        }
      } catch (error) {
        if (!isCurrent(identity, sequence)) return;
        showToast(t(`errors.${api.errorCode(error)}`));
        void refreshHistory(false);
      }
    },
    [applyHistory, isCurrent, refreshHistory, showToast, t],
  );

  const deleteSelected = useCallback(
    async (entries: HistoryEntry[]) => {
      const first = entries[0];
      if (!first) return;
      const { serverUrl, connectionRevision } = first;
      const identity = { serverUrl, connectionRevision };
      const ids = entries.map((entry) => entry.id);
      const sequence = actionSequence.current;
      if (!isCurrent(identity, sequence) || entries.some((entry) => !sameIdentity(identity, entry))) return;
      if (!(await window.confirm(t("bulkDeleteConfirm", { count: ids.length }))) || !isCurrent(identity, sequence)) return;
      try {
        const result = await api.deleteRemoteMany(ids, identity);
        if (!isCurrent(identity, sequence) || result.stale || !sameIdentity(identity, result.identity)) return;
        applyHistory(result, identity);
        const counts = {
          deleted: result.outcomes.filter((outcome) => outcome.status === "deleted").length,
          alreadyAbsent: result.outcomes.filter((outcome) => outcome.status === "alreadyAbsent")
            .length,
          failed: result.outcomes.filter((outcome) => outcome.status === "failed").length,
          notAttempted: result.outcomes.filter((outcome) => outcome.status === "notAttempted")
            .length,
        };
        showToast(t("bulkDeleteSummary", counts));
        void refreshHistory(false);
      } catch (error) {
        if (!isCurrent(identity, sequence)) return;
        showToast(t(`errors.${api.errorCode(error)}`));
        void refreshHistory(false);
      }
    },
    [applyHistory, isCurrent, refreshHistory, showToast, t],
  );

  const chooseZip = useCallback(
    async (name: string) => {
      if (!archivePrompt || !isCurrent(archivePrompt.identity)) return;
      const sequence = actionSequence.current;
      setArchiveBusy(true);
      try {
        const archive = await api.prepareArchive(
          archivePrompt.items.map((item) => item.path),
          name,
        );
        if (!isCurrent(archivePrompt.identity, sequence)) {
          void api.discardTemp(archive.path);
          return;
        }
        enqueue([{ path: archive.path, name: archive.name, temporary: true }], archivePrompt.options, archivePrompt.identity);
        setPassword("");
        setArchivePrompt(null);
      } catch (error) {
        if (isCurrent(archivePrompt.identity, sequence)) showToast(t(`errors.${api.errorCode(error)}`));
      } finally {
        if (isCurrent(archivePrompt.identity, sequence)) setArchiveBusy(false);
      }
    },
    [archivePrompt, enqueue, isCurrent, showToast, t],
  );

  const chooseSeparate = useCallback(() => {
    if (!archivePrompt || !isCurrent(archivePrompt.identity)) return;
    enqueue(archivePrompt.items, archivePrompt.options, archivePrompt.identity);
    setPassword("");
    setArchivePrompt(null);
  }, [archivePrompt, enqueue, isCurrent]);

  const cancelArchive = useCallback(() => {
    if (!archiveBusy) setArchivePrompt(null);
  }, [archiveBusy]);

  const checkForUpdates = useCallback(
    async (manual: boolean) => {
      if (updateBusy.current || updateInstalling.current) return;
      updateBusy.current = true;
      updateCheckedAt.current = Date.now();
      if (manual) {
        updateDismissed.current = null;
        setUpdate({ kind: "checking" });
      }
      try {
        const found = await checkUpdate();
        if (found) {
          availableRef.current = found;
          const dismissed = updateDismissed.current;
          const hidden = !manual && dismissed?.version === found.version &&
            Date.now() - dismissed.at < UPDATE_CHECK_MS;
          setUpdate(hidden
            ? { kind: "idle" }
            : { kind: "available", version: found.version, notes: found.body ?? undefined });
        } else {
          availableRef.current = null;
          setUpdate({ kind: "idle" });
          if (manual) showToast(t("upToDate"));
        }
      } catch (error) {
        // A failed background check leaves the current banner untouched.
        if (manual) {
          setUpdate({ kind: "idle" });
          showToast(String(error));
        }
      } finally {
        updateBusy.current = false;
      }
    },
    [showToast, t],
  );

  const installUpdate = useCallback(async () => {
    if (!api.isDesktop) return;
    const found = availableRef.current;
    if (!found) return;
    if (found.body) {
      savePendingReleaseNotes({ version: found.version, notes: found.body });
    }
    updateInstalling.current = true;
    try {
      setUpdate({ kind: "downloading", version: found.version });
      await found.downloadAndInstall();
      setUpdate({ kind: "ready", version: found.version });
      await relaunch();
    } catch {
      updateInstalling.current = false;
      setUpdate({ kind: "error", message: t("updateFailed") });
    }
  }, [t]);

  useEffect(() => {
    document.documentElement.lang = language;
  }, [language]);

  useEffect(() => {
    if (!boot || releaseNotesVersion.current === boot.version) return;
    releaseNotesVersion.current = boot.version;
    setReleaseNotes(takePendingReleaseNotes(boot.version));
  }, [boot?.version]);

  useEffect(() => {
    if (!boot || !api.isDesktop) return;
    const check = () => void checkForUpdates(false);
    const initial = window.setTimeout(check, 2000);
    const interval = window.setInterval(check, UPDATE_CHECK_MS);
    const onFocus = () => {
      if (document.visibilityState !== "visible") return;
      if (Date.now() - updateCheckedAt.current < UPDATE_FOCUS_MS) return;
      check();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onFocus);
    return () => {
      window.clearTimeout(initial);
      window.clearInterval(interval);
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onFocus);
    };
  }, [boot, checkForUpdates]);

  const commitConnection = useCallback(
    async (next: Settings, newKey: string, autostart: boolean | undefined) => {
      if (transition.current || awaitingBootstrap.current) throw { code: "connection_uncertain" };
      const expected = connectionIdentity(bootRef.current);
      if (
        expected &&
        !sameServerUrl(next.serverUrl, expected.serverUrl) &&
        !newKey.trim()
      ) {
        throw { code: "key_required" };
      }
      const pending = holdActions();
      transition.current = pending.done;
      setTransitioning(true);
      loadSequence.current += 1;
      actionSequence.current += 1;
      syncInFlight.current = null;
      syncQueued.current = false;
      setSyncing(false);
      setArchiveBusy(false);
      window.clearTimeout(toastTimer.current);
      setToast(null);

      const save = (allowFileFallback: boolean) =>
        api.saveConnection(next, newKey.trim(), allowFileFallback, expected);
      try {
        let result;
        try {
          result = await save(false);
        } catch (error) {
          if (api.errorCode(error) !== "keyring_unavailable" ||
              !(await window.confirm(`${t("keyringFallbackTitle")}\n\n${t("keyringFallbackBody")}`))) {
            throw error;
          }
          result = await save(true);
        }
        applyView(result.view);
        setSettingsOpen(false);
      } catch (error) {
        // An IPC error can follow a committed write. Resolve the public state
        // before allowing retries. Do not resend the draft automatically.
        const loaded = await load();
        if (loaded && !sameIdentity(connectionIdentity(loaded), expected)) setSettingsOpen(false);
        throw error;
      } finally {
        transition.current = null;
        setTransitioning(false);
        pending.release();
      }

      const committed = actionIdentity();
      const sequence = actionSequence.current;
      if (api.isDesktop && autostart !== undefined) {
        try {
          if (autostart) await enableAutostart();
          else await disableAutostart();
        } catch {
          if (committed && isCurrent(committed, sequence)) showToast(t("connectionSavedAutostartFailed"));
        }
      }
    },
    [actionIdentity, applyView, isCurrent, load, showToast, t],
  );

  if (fatal) {
    return (
      <main className="center">
        <div className="wizard">
          <h1>{t("appName")}</h1>
          <p className="muted">{t("errors.unknown")}</p>
          <button className="primary" onClick={() => void load()}>
            {t("retry")}
          </button>
        </div>
      </main>
    );
  }

  if (!boot) {
    return (
      <main className="center">
        <p className="muted">{t("loading")}</p>
      </main>
    );
  }

  if (boot.connectionBlocked) {
    return (
      <>
        <main className="center">
          <div className="wizard">
            <h1>{t("appName")}</h1>
            <p className="muted">{t("errors.connection_blocked")}</p>
            <button className="primary" onClick={() => void load()}>{t("retry")}</button>
          </div>
        </main>
        {releaseNotes && (
          <ReleaseNotesDialog
            release={releaseNotes}
            t={t}
            onClose={() => setReleaseNotes(null)}
          />
        )}
      </>
    );
  }

  if (wizard) {
    return (
      <>
        <Wizard
          initialLanguage={language}
          initialSettings={boot.settings}
          migration={Boolean(boot.settings.serverUrl) || boot.connectionSuspended}
          onRetry={boot.connectionSuspended ? () => void load() : undefined}
          onCommit={commitConnection}
        />
        {releaseNotes && (
          <ReleaseNotesDialog
            release={releaseNotes}
            t={t}
            onClose={() => setReleaseNotes(null)}
          />
        )}
      </>
    );
  }

  const openServer = async () => {
    const identity = actionIdentity();
    if (!identity) return;
    const sequence = actionSequence.current;
    try {
      await api.openPortal(identity.serverUrl);
    } catch (error) {
      if (isCurrent(identity, sequence)) showToast(t(`errors.${api.errorCode(error)}`));
    }
  };

  const serverHost = (() => {
    try {
      return new URL(boot.settings.serverUrl).host;
    } catch {
      return boot.settings.serverUrl;
    }
  })();
  const identity = connectionIdentity(boot);

  const historyList = (
    <HistoryList
      key={boot.connectionRevision ?? "no-connection"}
      entries={history}
      t={t}
      onCopy={(entry) => void copyLink(entry)}
      onDownload={(entry) => void downloadLink(entry)}
      onDelete={(entry) => void deleteRemote(entry)}
      onBulkDelete={(entries) => void deleteSelected(entries)}
      onAddFiles={() => void pickFiles()}
      onRefresh={() => void refreshHistory(true)}
      syncing={syncing}
      logsAvailable={logsAvailable}
      syncWarning={syncWarning}
      deleteEnabled={historyDurable && !transitioning}
      transitioning={transitioning}
      downloadingId={downloadingId}
    />
  );

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" aria-hidden="true">
            ↑
          </span>
          <div>
            <h1 className="wordmark">{t("appName")}</h1>
            <p className="server">{serverHost}</p>
          </div>
        </div>
        <nav className="section-tabs" aria-label={t("sections")}>
          <button
            type="button"
            className="section-tab"
            aria-current={view === "dispatch" ? "page" : undefined}
            disabled={transitioning}
            onClick={() => setView("dispatch")}
          >
            {t("dispatchTab")}
          </button>
          <button
            type="button"
            className="section-tab"
            aria-current={view === "sent" ? "page" : undefined}
            disabled={transitioning}
            onClick={() => setView("sent")}
          >
            {t("historyTitle")}
          </button>
          <button
            type="button"
            className="section-tab"
            aria-current={view === "requests" ? "page" : undefined}
            disabled={transitioning}
            onClick={() => setView("requests")}
          >
            {t("requestsTab")}
          </button>
        </nav>
        <div className="topbar-actions">
          <button className="link" disabled={transitioning} onClick={() => void openServer()}>
            {t("openPortal")}
          </button>
          <button
            className="link"
            disabled={transitioning}
            aria-keyshortcuts="Control+, Meta+,"
            onClick={() => setSettingsOpen(true)}
          >
            {t("settings")}
          </button>
        </div>
      </header>

      <UpdateBanner
        status={update}
        t={t}
        onInstall={() => void installUpdate()}
        onDismiss={() => {
          if (update.kind === "available") {
            updateDismissed.current = { version: update.version, at: Date.now() };
          }
          setUpdate({ kind: "idle" });
        }}
      />

      <main className="app-main">
      {view === "dispatch" ? (
      <>
      <div className="desk">
        <section className="compose">
          <div className="compose-head">
            <h2>{t("composeTitle")}</h2>
          </div>
          <div className="options">
            <label>
              {t("days")}
              <input
                type="number"
                min={0}
                max={100000}
                value={days}
                placeholder={t("daysUnit")}
                onChange={(event) => setDays(clampUploadLimit(event.target.value))}
              />
              <span className="hint">{days === 0 ? t("noExpiry") : t("daysUnit")}</span>
            </label>
            <label>
              {t("downloads")}
              <input
                type="number"
                min={0}
                max={100000}
                value={downloads}
                placeholder={t("zeroUnlimited")}
                onChange={(event) => setDownloads(clampUploadLimit(event.target.value))}
              />
              <span className="hint">{t("zeroUnlimited")}</span>
            </label>
            <label className="grow">
              {t("password")}
              <input
                type="password"
                value={password}
                placeholder={t("optional")}
                onChange={(event) => setPassword(event.target.value)}
              />
            </label>
          </div>
          <DropZone
            title={t("dropTitle")}
            hint={t("dropHint")}
            openLabel={t("chooseFiles")}
            onOpen={() => void pickFiles()}
            onDrop={(paths) =>
              requestUpload(
                paths.map((path) => ({ path, name: path.split(/[\\/]/).pop() || path })),
                currentOptions(),
              )
            }
          />
          <div className="actions">
            <button
              className="primary"
              disabled={transitioning}
              aria-keyshortcuts="Control+O Meta+O"
              onClick={() => void pickFiles()}
            >
              {t("chooseFiles")}
            </button>
            <button disabled={transitioning} onClick={() => void pickFolder()}>{t("chooseFolder")}</button>
          </div>
          <div className="actions-secondary">
            <button className="link" disabled={transitioning} onClick={() => void pasteFromClipboard()}>
              {t("pasteImage")}
            </button>
            <button className="link" disabled={transitioning} onClick={() => void pasteTextFromClipboard()}>
              {t("pasteText")}
            </button>
          </div>
        </section>

        <div className="side">
          <UploadQueue
            items={queue}
            t={t}
            onCancelAll={cancelAll}
            onClearFinished={clearFinished}
            transitioning={transitioning}
          />
        </div>
      </div>

      {historyList}
      </>
      ) : view === "sent" ? (
        <div className="sent-view">{historyList}</div>
      ) : identity ? (
        <FileRequests
          key={boot.connectionRevision ?? "no-connection"}
          identity={identity}
          revision={requestsRevision}
          t={t}
          transitioning={transitioning}
          onToast={showToast}
          onOpenPortal={() => void openServer()}
          onRequestsChanged={() => void refreshHistory(false)}
        />
      ) : null}
      </main>

      <footer className="footer">
        <span>{t("version", { version: boot.version })}</span>
        <span>
          {boot.keyPresent
            ? t("keyPresent", {
                source:
                  boot.keySource === "file" ? t("sourceFile") : t("sourceKeyring"),
              })
            : t("keyMissing")}
        </span>
      </footer>

      {settingsOpen && (
        <SettingsDialog
          boot={boot}
          t={t}
          onClose={() => setSettingsOpen(false)}
          onSave={async (settings, key, autostart) => {
            await commitConnection(settings, key, autostart);
          }}
          onCheckUpdates={() => checkForUpdates(true)}
        />
      )}

      {archivePrompt && (
        <ArchiveDialog
          names={archivePrompt.items.map((item) => item.name)}
          suggestedName={archivePrompt.suggestedName}
          busy={archiveBusy}
          t={t}
          onZip={(name) => void chooseZip(name)}
          onSeparate={chooseSeparate}
          onCancel={cancelArchive}
        />
      )}

      {releaseNotes && (
        <ReleaseNotesDialog
          release={releaseNotes}
          t={t}
          onClose={() => setReleaseNotes(null)}
        />
      )}

      {toast && (
        <div className="toast" role="status" aria-live="polite">
          {toast}
        </div>
      )}
    </div>
  );
}
