import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { enable as enableAutostart, disable as disableAutostart } from "@tauri-apps/plugin-autostart";
import { relaunch } from "@tauri-apps/plugin-process";
import { check as checkUpdate } from "@tauri-apps/plugin-updater";

import * as api from "./api";
import { translate } from "./i18n";
import { filterActivePaths } from "./dedupe";
import { suggestArchiveName } from "./archive";
import { currentHistory } from "./history";
import { clampUploadLimit } from "./numbers";
import { sameServerUrl } from "./url";
import type {
  Bootstrap,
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
import UpdateBanner from "./components/UpdateBanner";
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
  connectionRevision: string;
};

export default function App() {
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [wizard, setWizard] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [queue, setQueue] = useState<QueueItem[]>([]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [toast, setToast] = useState<string | null>(null);
  const [update, setUpdate] = useState<UpdateStatus>({ kind: "idle" });
  const [days, setDays] = useState(5);
  const [downloads, setDownloads] = useState(0);
  const [password, setPassword] = useState("");
  const [archivePrompt, setArchivePrompt] = useState<ArchivePrompt | null>(null);
  const [archiveBusy, setArchiveBusy] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [logsAvailable, setLogsAvailable] = useState(true);
  const [syncWarning, setSyncWarning] = useState(false);

  const queueRef = useRef<QueueItem[]>([]);
  const runningRef = useRef(false);
  const cancelledRef = useRef(false);
  const currentRef = useRef<{ key: string; uploadId: string } | null>(null);
  const availableRef = useRef<AvailableUpdate | null>(null);
  const syncInFlight = useRef(false);
  const syncQueued = useRef(false);
  const historyVersion = useRef(0);
  const bootRef = useRef<Bootstrap | null>(null);
  const loadSequence = useRef(0);

  const language: Language = boot?.settings.language === "it" ? "it" : "en";
  const refreshSeconds = boot?.settings.refreshSeconds ?? 60;
  const t = useCallback(
    (key: string, values?: Record<string, string | number>) => translate(language, key, values),
    [language],
  );

  const showToast = useCallback((message: string) => {
    setToast(message);
    window.setTimeout(() => setToast(null), 3200);
  }, []);

  const refreshHistory = useCallback(
    async (manual = false) => {
      if (!api.isDesktop) return;
      const requestBoot = bootRef.current;
      if (!requestBoot?.keyPresent || !requestBoot.connectionRevision) return;
      const requestRevision = requestBoot.connectionRevision;
      if (syncInFlight.current) {
        syncQueued.current = true;
        return;
      }
      syncInFlight.current = true;
      setSyncing(true);
      const version = historyVersion.current;
      try {
        const result = await api.syncHistory(requestRevision);
        const currentBoot = bootRef.current;
        const stillCurrent =
          currentBoot?.connectionRevision === requestRevision &&
          version === historyVersion.current;
        if (stillCurrent && !result.stale) {
          setHistory(
            currentHistory(
              result.history ?? [],
              currentBoot.settings.serverUrl,
              currentBoot.connectionRevision,
            ),
          );
          setLogsAvailable(result.logsAvailable ?? true);
          setSyncWarning(false);
        } else if (stillCurrent && result.stale) {
          // A mutation on the same connection won the race: request a fresh
          // snapshot without publishing the older HTTP result.
          syncQueued.current = true;
        }
      } catch (error) {
        const currentBoot = bootRef.current;
        if (currentBoot?.connectionRevision !== requestRevision) return;
        const code = api.errorCode(error);
        if (code === "unauthorized" || code === "forbidden") {
          setSyncWarning(true);
          if (manual) showToast(t("syncWarning"));
        } else if (manual) {
          showToast(t(`errors.${code}`));
        }
      } finally {
        syncInFlight.current = false;
        setSyncing(false);
        if (syncQueued.current) {
          syncQueued.current = false;
          window.setTimeout(() => {
            void refreshHistory(false);
          }, 0);
        }
      }
    },
    [showToast, t],
  );

  const applyView = useCallback((data: Bootstrap) => {
    bootRef.current = data;
    setBoot(data);
    setHistory(
      currentHistory(data.history, data.settings.serverUrl, data.connectionRevision),
    );
    historyVersion.current += 1;
    setDays(data.settings.days);
    setDownloads(data.settings.downloads);
    setWizard(!data.keyPresent || !data.settings.serverUrl);
  }, []);

  const load = useCallback(async () => {
    const sequence = ++loadSequence.current;
    try {
      const data = await api.bootstrap();
      if (sequence !== loadSequence.current) return;
      applyView(data);
      setFatal(null);
    } catch {
      if (sequence === loadSequence.current) setFatal("unknown");
    }
  }, [applyView]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!boot?.keyPresent || !boot.settings.serverUrl) return;
    void refreshHistory(false);
  }, [boot, refreshHistory]);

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
    const unlisten = listen<ProgressEvent>("upload-progress", (event) => {
      const { id, sent, total } = event.payload;
      queueRef.current = queueRef.current.map((item) =>
        item.key === id ? { ...item, sent, total } : item,
      );
      setQueue([...queueRef.current]);
    });
    return () => {
      void unlisten.then((off) => off());
    };
  }, []);

  const patch = useCallback((key: string, values: Partial<QueueItem>) => {
    queueRef.current = queueRef.current.map((item) =>
      item.key === key ? { ...item, ...values } : item,
    );
    setQueue([...queueRef.current]);
  }, []);

  const notify = useCallback(async (count: number) => {
    if (!api.isDesktop) return;
    try {
      let granted = await isPermissionGranted();
      if (!granted) granted = (await requestPermission()) === "granted";
      if (granted) {
        await sendNotification({
          title: translate(language, "notifyDoneTitle"),
          body: translate(language, "notifyDoneBody", { count }),
        });
      }
    } catch {
      /* notifications are optional */
    }
  }, [language]);

  const runQueue = useCallback(async () => {
    if (runningRef.current) return;
    runningRef.current = true;
    cancelledRef.current = false;
    const links: string[] = [];
    let batchRevision = "";
    for (;;) {
      if (cancelledRef.current) break;
      const next = queueRef.current.find((item) => item.status === "queued");
      if (!next) break;
      batchRevision = next.connectionRevision;
      patch(next.key, { status: "uploading", sent: 0 });
      currentRef.current = { key: next.key, uploadId: next.key };
      try {
        const result = await api.uploadFile({
          id: next.key,
          path: next.path,
          name: next.name,
          isFolder: next.isFolder,
          temporary: Boolean(next.temporary),
          connectionRevision: next.connectionRevision,
          options: next.options,
        });
        const currentBoot = bootRef.current;
        if (result.stale) {
          patch(next.key, { status: "stale", error: "stale_connection" });
        } else if (currentBoot?.connectionRevision === result.connectionRevision) {
          const entry = result.entry;
          if (entry) {
            patch(next.key, { status: "done", sent: next.size ?? 0 });
            links.push(entry.url);
            historyVersion.current += 1;
            setHistory((current) => [entry, ...current]);
          } else {
            patch(next.key, { status: "failed", error: "invalid_response" });
          }
        } else {
          patch(next.key, { status: "stale", error: "stale_connection" });
          syncQueued.current = true;
        }
      } catch (error) {
        const code = api.errorCode(error);
        patch(next.key, {
          status: code === "cancelled" ? "cancelled" : "failed",
          error: code,
        });
        if (next.temporary) void api.discardTemp(next.path);
        // The request may have reached the server even if the response was
        // lost or rejected locally. Reconcile the current connection instead
        // of assuming the share does not exist.
        void refreshHistory(false);
      }
    }
    runningRef.current = false;
    currentRef.current = null;
    if (links.length && bootRef.current?.connectionRevision === batchRevision) {
      try {
        await api.copyText(links.join("\n"));
        showToast(t("copied") + (links.length > 1 ? ` (${links.length})` : ""));
      } catch (error) {
        showToast(t(`errors.${api.errorCode(error)}`));
      }
      void notify(links.length);
      void refreshHistory(false);
    }
  }, [notify, patch, refreshHistory, showToast, t]);

  const enqueue = useCallback(
    (items: UploadCandidate[], options: UploadOptions) => {
      const currentBoot = bootRef.current;
      const connectionRevision = currentBoot?.connectionRevision;
      if (!connectionRevision) return;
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
        connectionRevision,
        options,
        sent: 0,
        size: undefined,
      }));
      queueRef.current = [...queueRef.current, ...created];
      setQueue([...queueRef.current]);
      void runQueue();
    },
    [runQueue],
  );

  const requestUploadFor = useCallback(
    (items: UploadCandidate[], options: UploadOptions, connectionRevision: string) => {
      if (bootRef.current?.connectionRevision !== connectionRevision) {
        showToast(t("errors.stale_connection"));
        return;
      }
      const unique = items.filter(
        (item, index) => items.findIndex((candidate) => candidate.path === item.path) === index,
      );
      const allowed = new Set(filterActivePaths(queueRef.current, unique.map((item) => item.path)));
      const fresh = unique.filter((item) => allowed.has(item.path));
      if (!fresh.length) return;
      if (fresh.length === 1) {
        enqueue(fresh, options);
        setPassword("");
        return;
      }
      setArchivePrompt({
        items: fresh,
        options,
        suggestedName: suggestArchiveName(fresh.map((item) => item.path)),
        connectionRevision,
      });
    },
    [enqueue, showToast, t],
  );

  const requestUpload = useCallback(
    (items: UploadCandidate[], options: UploadOptions) => {
      const connectionRevision = bootRef.current?.connectionRevision;
      if (!connectionRevision) return;
      requestUploadFor(items, options, connectionRevision);
    },
    [requestUploadFor],
  );


  const currentOptions = (): UploadOptions => ({ days, downloads, password });

  const pickFiles = useCallback(async () => {
    if (!api.isDesktop) return;
    const intentRevision = bootRef.current?.connectionRevision;
    if (!intentRevision) return;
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
        intentRevision,
      );
    } catch {
      showToast(t("pickFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requestUploadFor, days, downloads, password, showToast, t]);

  const pickFolder = useCallback(async () => {
    if (!api.isDesktop) return;
    const intentRevision = bootRef.current?.connectionRevision;
    if (!intentRevision) return;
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
        intentRevision,
      );
    } catch {
      showToast(t("pickFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requestUploadFor, days, downloads, password, showToast, t]);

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
    const intentRevision = bootRef.current?.connectionRevision;
    if (!intentRevision) return;
    try {
      const image = await api.pasteImage();
      if (!image) {
        showToast(t("pasteEmpty"));
        return;
      }
      requestUploadFor(
        [{ path: image.path, name: image.name, temporary: true }],
        currentOptions(),
        intentRevision,
      );
    } catch {
      showToast(t("pasteFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requestUploadFor, days, downloads, password, showToast, t]);

  const cancelAll = useCallback(() => {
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
  }, []);

  const clearFinished = useCallback(() => {
    queueRef.current = queueRef.current.filter(
      (item) => item.status === "queued" || item.status === "uploading",
    );
    setQueue([...queueRef.current]);
  }, []);

  const copyLink = useCallback(
    async (url: string) => {
      try {
        await api.copyText(url);
        showToast(t("copied"));
      } catch (error) {
        showToast(t(`errors.${api.errorCode(error)}`));
      }
    },
    [showToast, t],
  );

  const deleteRemote = useCallback(
    async (entry: HistoryEntry) => {
      const intent = {
        id: entry.id,
        revision: entry.connectionRevision,
        name: entry.name,
      };
      if (!intent.revision) return;
      if (!(await window.confirm(t("deleteConfirm", { name: intent.name })))) return;
      try {
        const result = await api.deleteRemote(intent.id, intent.revision);
        const currentBoot = bootRef.current;
        if (currentBoot?.connectionRevision !== intent.revision || result.stale) {
          showToast(t("errors.stale_connection"));
          void refreshHistory(true);
          return;
        }
        if (result.history) {
          setHistory(
            currentHistory(result.history, currentBoot.settings.serverUrl, currentBoot.connectionRevision),
          );
          historyVersion.current += 1;
          showToast(t("deletedFromServer"));
        }
      } catch (error) {
        showToast(t(`errors.${api.errorCode(error)}`));
        if (api.errorCode(error) === "stale_profile") void refreshHistory(true);
      }
    },
    [refreshHistory, showToast, t],
  );

  const deleteSelected = useCallback(
    async (ids: string[], connectionRevision: string) => {
      const intent = { ids: [...ids], revision: connectionRevision };
      if (!intent.ids.length) return;
      if (!(await window.confirm(t("bulkDeleteConfirm", { count: intent.ids.length })))) return;
      try {
        const result = await api.deleteRemoteMany(intent.ids, intent.revision);
        const currentBoot = bootRef.current;
        if (currentBoot?.connectionRevision !== intent.revision || result.stale) {
          showToast(t("errors.stale_connection"));
          void refreshHistory(true);
          return;
        }
        if (result.history) {
          setHistory(
            currentHistory(result.history, currentBoot.settings.serverUrl, currentBoot.connectionRevision),
          );
          historyVersion.current += 1;
        }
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
        showToast(t(`errors.${api.errorCode(error)}`));
        if (api.errorCode(error) === "stale_profile") void refreshHistory(true);
      }
    },
    [refreshHistory, showToast, t],
  );

  const chooseZip = useCallback(
    async (name: string) => {
      if (!archivePrompt) return;
      setArchiveBusy(true);
      try {
        const archive = await api.prepareArchive(
          archivePrompt.items.map((item) => item.path),
          name,
        );
        if (bootRef.current?.connectionRevision !== archivePrompt.connectionRevision) {
          void api.discardTemp(archive.path);
          showToast(t("errors.stale_connection"));
          setArchivePrompt(null);
          return;
        }
        enqueue([{ path: archive.path, name: archive.name, temporary: true }], archivePrompt.options);
        setPassword("");
        setArchivePrompt(null);
      } catch (error) {
        showToast(t(`errors.${api.errorCode(error)}`));
      } finally {
        setArchiveBusy(false);
      }
    },
    [archivePrompt, enqueue, showToast, t],
  );

  const chooseSeparate = useCallback(() => {
    if (!archivePrompt) return;
    if (bootRef.current?.connectionRevision !== archivePrompt.connectionRevision) {
      showToast(t("errors.stale_connection"));
      setArchivePrompt(null);
      return;
    }
    enqueue(archivePrompt.items, archivePrompt.options);
    setPassword("");
    setArchivePrompt(null);
  }, [archivePrompt, enqueue, showToast, t]);

  const cancelArchive = useCallback(() => {
    if (!archiveBusy) setArchivePrompt(null);
  }, [archiveBusy]);

  const checkForUpdates = useCallback(
    async (manual: boolean) => {
      setUpdate({ kind: "checking" });
      try {
        const found = await checkUpdate();
        if (found) {
          availableRef.current = found;
          setUpdate({ kind: "available", version: found.version, notes: found.body ?? undefined });
        } else {
          availableRef.current = null;
          setUpdate({ kind: "idle" });
          if (manual) showToast(t("upToDate"));
        }
      } catch (error) {
        setUpdate({ kind: "idle" });
        if (manual) showToast(String(error));
      }
    },
    [showToast, t],
  );

  const installUpdate = useCallback(async () => {
    if (!api.isDesktop) return;
    const found = availableRef.current;
    if (!found) return;
    try {
      setUpdate({ kind: "downloading", version: found.version });
      await found.downloadAndInstall();
      setUpdate({ kind: "ready", version: found.version });
      await relaunch();
    } catch {
      setUpdate({ kind: "error", message: t("updateFailed") });
    }
  }, [t]);

  useEffect(() => {
    document.documentElement.lang = language;
  }, [language]);

  useEffect(() => {
    if (!boot || !api.isDesktop) return;
    const timer = window.setTimeout(() => {
      void checkForUpdates(false);
    }, 2000);
    return () => window.clearTimeout(timer);
  }, [boot, checkForUpdates]);

  const commitConnection = useCallback(
    async (next: Settings, newKey: string, autostart: boolean) => {
      const currentBoot = bootRef.current;
      const expectedRevision = currentBoot?.connectionRevision ?? null;
      if (
        expectedRevision !== null &&
        !sameServerUrl(next.serverUrl, currentBoot?.settings.serverUrl ?? "") &&
        !newKey.trim()
      ) {
        throw { code: "key_required" };
      }
      const save = async (allowFileFallback: boolean) =>
        api.saveConnection(next, newKey.trim(), allowFileFallback, expectedRevision);
      let result;
      try {
        result = await save(false);
      } catch (error) {
        if (api.errorCode(error) === "keyring_unavailable") {
          if (
            !(await window.confirm(
              `${t("keyringFallbackTitle")}\n\n${t("keyringFallbackBody")}`,
            ))
          ) {
            void load();
            throw error;
          }
          try {
            result = await save(true);
          } catch (retryError) {
            void load();
            throw retryError;
          }
        } else {
          // The response may have been lost after a successful commit. Reload
          // the public state instead of sending the key again automatically.
          void load();
          throw error;
        }
      }

      loadSequence.current += 1;
      applyView(result.view);
      if (result.connectionChanged) {
        cancelAll();
        setArchivePrompt(null);
      }
      setWizard(false);
      setSettingsOpen(false);

      if (api.isDesktop) {
        try {
          if (autostart) await enableAutostart();
          else await disableAutostart();
        } catch {
          showToast(t("connectionSavedAutostartFailed"));
        }
      }
    },
    [applyView, cancelAll, load, showToast, t],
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

  if (wizard) {
    return (
      <Wizard
        initialLanguage={language}
        initialSettings={boot.settings}
        migration={Boolean(boot.settings.serverUrl) || boot.connectionSuspended}
        onCommit={commitConnection}
      />
    );
  }

  const openServer = async () => {
    if (!boot) return;
    try {
      await api.openPortal(boot.settings.serverUrl);
    } catch (error) {
      showToast(t(`errors.${api.errorCode(error)}`));
    }
  };

  const serverHost = (() => {
    try {
      return new URL(boot.settings.serverUrl).host;
    } catch {
      return boot.settings.serverUrl;
    }
  })();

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
        <div className="topbar-actions">
          <button className="link" onClick={() => void openServer()}>
            {t("openPortal")}
          </button>
          <button className="link" onClick={() => setSettingsOpen(true)}>
            {t("settings")}
          </button>
        </div>
      </header>

      <UpdateBanner
        status={update}
        t={t}
        onInstall={() => void installUpdate()}
        onDismiss={() => setUpdate({ kind: "idle" })}
      />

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
            onDrop={(paths) =>
              requestUpload(
                paths.map((path) => ({ path, name: path.split(/[\\/]/).pop() || path })),
                currentOptions(),
              )
            }
          />
          <div className="actions">
            <button className="primary" onClick={() => void pickFiles()}>
              {t("chooseFiles")}
            </button>
            <button onClick={() => void pickFolder()}>{t("chooseFolder")}</button>
            <button className="link" onClick={() => void pasteFromClipboard()}>
              {t("pasteImage")}
            </button>
          </div>
        </section>

        <div className="side">
          <UploadQueue
            items={queue}
            t={t}
            onCancelAll={cancelAll}
            onClearFinished={clearFinished}
          />
        </div>
      </div>

      <HistoryList
        key={boot.connectionRevision ?? "no-connection"}
        entries={history}
        t={t}
        onCopy={(entry) => void copyLink(entry.url)}
        onDelete={(entry) => void deleteRemote(entry)}
        onBulkDelete={(ids, connectionRevision) =>
          void deleteSelected(ids, connectionRevision)
        }
        onRefresh={() => void refreshHistory(true)}
        syncing={syncing}
        logsAvailable={logsAvailable}
        syncWarning={syncWarning}
        connectionRevision={boot.connectionRevision}
      />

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

      {toast && (
        <div className="toast" role="status" aria-live="polite">
          {toast}
        </div>
      )}
    </div>
  );
}
