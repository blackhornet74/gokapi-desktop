import { useEffect, useRef, useState } from "react";
import { isEnabled } from "@tauri-apps/plugin-autostart";

import * as api from "../api";
import { useDialogFocus } from "../dialogFocus";
import { clampUploadLimit } from "../numbers";
import { changeTheme, isThemePreference, loadTheme, type ThemePreference } from "../theme";
import { isInsecureHttp, sameServerUrl } from "../url";
import type { Bootstrap, Language, Settings } from "../types";

interface Props {
  boot: Bootstrap;
  t: (key: string, values?: Record<string, string | number>) => string;
  onClose: () => void;
  onSave: (
    settings: Settings,
    key: string,
    autostart: boolean,
  ) => Promise<void>;
  onCheckUpdates: () => Promise<void>;
}

export default function SettingsDialog({ boot, t, onClose, onSave, onCheckUpdates }: Props) {
  const [serverUrl, setServerUrl] = useState(boot.settings.serverUrl);
  const [days, setDays] = useState(boot.settings.days);
  const [downloads, setDownloads] = useState(boot.settings.downloads);
  const [language, setLanguage] = useState<Language>(
    boot.settings.language === "it" ? "it" : "en",
  );
  const [refreshSeconds, setRefreshSeconds] = useState(boot.settings.refreshSeconds ?? 60);
  const [theme, setTheme] = useState<ThemePreference>(loadTheme);
  const [apiKey, setApiKey] = useState("");
  const [autostart, setAutostart] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const modalRef = useRef<HTMLDivElement>(null);

  useDialogFocus(modalRef, () => {
    if (!busy) onClose();
  });

  useEffect(() => {
    if (!api.isDesktop) return;
    void isEnabled()
      .then(setAutostart)
      .catch(() => setAutostart(false));
  }, []);

  async function save() {
    if (!sameServerUrl(serverUrl, boot.settings.serverUrl) && !apiKey.trim()) {
      setError(t("errors.key_required"));
      return;
    }
    if (isInsecureHttp(serverUrl) && !(await window.confirm(t("httpConfirm")))) return;
    setBusy(true);
    setError(null);
    try {
      await onSave(
        {
          serverUrl,
          days: clampUploadLimit(days),
          downloads: clampUploadLimit(downloads),
          language,
          refreshSeconds,
        },
        apiKey,
        autostart,
      );
      setApiKey("");
      onClose();
    } catch (failure) {
      setError(t(`errors.${api.errorCode(failure)}`));
    } finally {
      setBusy(false);
    }
  }

  async function checkUpdates() {
    setBusy(true);
    setError(null);
    try {
      await onCheckUpdates();
    } finally {
      setBusy(false);
    }
  }

  const keyInvalid =
    error === t("errors.key_required") ||
    error === t("errors.unauthorized") ||
    error === t("errors.forbidden");
  const urlInvalid = error === t("errors.invalid_url");

  function selectTheme(value: string) {
    if (!isThemePreference(value)) return;
    setTheme(value);
    changeTheme(value);
  }

  return (
    <div className="overlay">
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
        ref={modalRef}
        tabIndex={-1}
      >
        <div className="panel-head">
          <h2 id="settings-title">{t("settings")}</h2>
          <button className="small" onClick={onClose} disabled={busy}>
            {t("close")}
          </button>
        </div>

        <h3>{t("connection")}</h3>
        <label>
          {t("serverUrl")}
          <input
            type="url"
            value={serverUrl}
            onChange={(event) => setServerUrl(event.target.value)}
            aria-invalid={urlInvalid || undefined}
            aria-describedby={error ? "settings-error" : undefined}
          />
          {isInsecureHttp(serverUrl) && (
            <span className="hint sync-warning">{t("httpWarning")}</span>
          )}
        </label>
        <label>
          {t("replaceKey")}
          <input
            type="password"
            value={apiKey}
            onChange={(event) => setApiKey(event.target.value)}
            placeholder={boot.keyPresent ? "••••••••" : t("keyMissing")}
            aria-invalid={keyInvalid || undefined}
            aria-describedby={error ? "settings-error" : undefined}
          />
          <span className="hint">
            {boot.keyPresent
              ? t("keyPresent", {
                  source: boot.keySource === "file" ? t("sourceFile") : t("sourceKeyring"),
                })
              : t("keyMissing")}
          </span>
        </label>

        <h3>{t("defaultsTitle")}</h3>
        <div className="grid two">
          <label>
            {t("days")}
            <input
              type="number"
              min={0}
              max={100000}
              value={days}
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
              onChange={(event) => setDownloads(clampUploadLimit(event.target.value))}
            />
            <span className="hint">{t("zeroUnlimited")}</span>
          </label>
        </div>

        <label>
          {t("language")}
          <select
            value={language}
            onChange={(event) => setLanguage(event.target.value === "it" ? "it" : "en")}
          >
            <option value="en">English</option>
            <option value="it">Italiano</option>
          </select>
        </label>

        <label>
          {t("refreshInterval")}
          <select
            value={refreshSeconds}
            onChange={(event) => setRefreshSeconds(Number(event.target.value) || 0)}
          >
            <option value={30}>30 s</option>
            <option value={60}>1 min</option>
            <option value={300}>5 min</option>
            <option value={900}>15 min</option>
            <option value={1800}>30 min</option>
            <option value={0}>{t("refreshManual")}</option>
          </select>
          <span className="hint">{t("refreshIntervalHint")}</span>
        </label>

        <label className="check">
          <input
            type="checkbox"
            checked={autostart}
            onChange={(event) => setAutostart(event.target.checked)}
          />
          <span>
            <strong>{t("autostart")}</strong>
            <span className="hint">{t("autostartHint")}</span>
          </span>
        </label>

        <h3>{t("appearance")}</h3>
        <label>
          {t("theme")}
          <select value={theme} onChange={(event) => selectTheme(event.target.value)}>
            <option value="system">{t("themeSystem")}</option>
            <option value="light">{t("themeLight")}</option>
            <option value="dark">{t("themeDark")}</option>
            <option value="christmas">{t("themeChristmas")}</option>
          </select>
          <span className="hint">{t("themeHint")}</span>
        </label>

        <h3>{t("updates")}</h3>
        <p className="muted small">{t("version", { version: boot.version })}</p>

        {error && <div className="notice error" id="settings-error" role="alert">{error}</div>}

        <div className="row end">
          <button onClick={() => void checkUpdates()} disabled={busy}>
            {busy ? t("checking") : t("checkUpdates")}
          </button>
          <button className="primary" onClick={() => void save()} disabled={busy}>
            {busy ? t("loading") : t("save")}
          </button>
        </div>
      </div>
    </div>
  );
}
