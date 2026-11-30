import { useEffect, useState } from "react";
import { isEnabled } from "@tauri-apps/plugin-autostart";

import * as api from "../api";
import { formatBytes, translate } from "../i18n";
import { clampUploadLimit } from "../numbers";
import { isInsecureHttp } from "../url";
import type { Language, ServerInfo, Settings } from "../types";

interface Props {
  initialLanguage: Language;
  initialSettings: Settings;
  migration: boolean;
  onRetry?: () => void;
  onCommit: (settings: Settings, key: string, autostart: boolean | undefined) => Promise<void>;
}

export default function Wizard({
  initialLanguage,
  initialSettings,
  migration,
  onRetry,
  onCommit,
}: Props) {
  const [language, setLanguage] = useState<Language>(initialLanguage);
  const [step, setStep] = useState<1 | 2>(1);
  const [serverUrl, setServerUrl] = useState(initialSettings.serverUrl);
  const [apiKey, setApiKey] = useState("");
  const [info, setInfo] = useState<ServerInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [days, setDays] = useState(initialSettings.days);
  const [downloads, setDownloads] = useState(initialSettings.downloads);
  const [autostart, setAutostart] = useState(false);
  const [autostartChoice, setAutostartChoice] = useState<boolean>();

  useEffect(() => {
    if (!migration || !api.isDesktop) return;
    let mounted = true;
    void isEnabled().then((enabled) => {
      if (mounted) setAutostart(enabled);
    }).catch(() => {});
    return () => { mounted = false; };
  }, [migration]);

  const t = (key: string, values?: Record<string, string | number>) =>
    translate(language, key, values);

  async function verify() {
    if (isInsecureHttp(serverUrl) && !(await window.confirm(t("httpConfirm")))) return;
    setBusy(true);
    setError(null);
    try {
      const result = await api.verifyServer(serverUrl, apiKey);
      setInfo(result);
      if (!result.e2e) setStep(2);
    } catch (failure) {
      setError(t(`errors.${api.errorCode(failure)}`));
      setInfo(null);
    } finally {
      setBusy(false);
    }
  }

  async function finish() {
    if (!apiKey.trim()) {
      setError(t("errors.unauthorized"));
      return;
    }
    if (isInsecureHttp(serverUrl) && !(await window.confirm(t("httpConfirm")))) return;
    setBusy(true);
    setError(null);
    try {
      await onCommit(
        {
          serverUrl,
          days: clampUploadLimit(days),
          downloads: clampUploadLimit(downloads),
          language,
          refreshSeconds: initialSettings.refreshSeconds,
        },
        apiKey.trim(),
        migration ? autostartChoice : (autostartChoice ?? false),
      );
    } catch (failure) {
      setError(t(`errors.${api.errorCode(failure)}`));
    } finally {
      setBusy(false);
    }
  }

  return (
    <main className="center">
      <div className="wizard">
        <div className="wizard-head">
          <div className="brand">
            <span className="brand-mark" aria-hidden="true">
              ↑
            </span>
            <div>
              <h1>{t("wizardTitle")}</h1>
              <p className="muted small">{t("tagline")}</p>
              <p className="step">{step} / 2</p>
            </div>
          </div>
          <select
            aria-label={t("language")}
            value={language}
            onChange={(event) => setLanguage(event.target.value === "it" ? "it" : "en")}
          >
            <option value="en">English</option>
            <option value="it">Italiano</option>
          </select>
        </div>

        {step === 1 ? (
          <>
            <p className="muted">
              {migration ? t("migrationIntro") : t("wizardIntro")}
            </p>
            <label>
              {t("serverUrl")}
              <input
                type="url"
                placeholder={t("serverUrlHint")}
                value={serverUrl}
                onChange={(event) => setServerUrl(event.target.value)}
                autoFocus
              />
              {isInsecureHttp(serverUrl) && (
                <span className="hint sync-warning">{t("httpWarning")}</span>
              )}
            </label>
            <label>
              {t("apiKey")}
              <input
                type="password"
                value={apiKey}
                onChange={(event) => setApiKey(event.target.value)}
              />
              <span className="hint">{t("apiKeyHint")}</span>
            </label>

            {info && (
              <div className={`notice ${info.e2e ? "warn" : "ok"}`} role="status">
                <strong>{t("verified")}</strong>
                <div>{t("serverLimits", { size: formatBytes(info.maxFileSizeMb * 1024 * 1024) })}</div>
                {info.e2e && <div>{t("e2eWarning")}</div>}
              </div>
            )}
            {error && <div className="notice error" role="alert">{error}</div>}

            <div className="row">
              {onRetry && <button onClick={onRetry} disabled={busy}>{t("retry")}</button>}
              <button onClick={() => void verify()} disabled={busy || !serverUrl || !apiKey}>
                {busy ? t("verifying") : t("verify")}
              </button>
              <button
                className="primary"
                onClick={() => setStep(2)}
                disabled={busy || !serverUrl || !apiKey || Boolean(info?.e2e)}
              >
                {t("continue")}
              </button>
            </div>
          </>
        ) : (
          <>
            <h2>{t("defaultsTitle")}</h2>
            <p className="muted">{t("defaultsHint")}</p>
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
            <label className="check">
              <input
                type="checkbox"
                checked={autostartChoice ?? autostart}
                onChange={(event) => setAutostartChoice(event.target.checked)}
              />
              <span>
                <strong>{t("autostart")}</strong>
                <span className="hint">{t("autostartHint")}</span>
              </span>
            </label>
            {error && <div className="notice error" role="alert">{error}</div>}
            <div className="row">
              <button onClick={() => setStep(1)} disabled={busy}>
                {t("back")}
              </button>
              <button className="primary" onClick={() => void finish()} disabled={busy}>
                {busy ? t("loading") : t("finish")}
              </button>
            </div>
          </>
        )}
      </div>
    </main>
  );
}
