import { useCallback, useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  LoaderCircle,
  RefreshCw,
  Settings,
  Wrench,
  X,
} from "lucide-react";
import {
  getFinderExtensionStatus,
  openExternalUrl,
  openFinderExtensionSettings,
  repairFinderExtension,
} from "../lib/archive";
import { checkForUpdates, UPDATE_FEED_URL, type UpdateCheckResult } from "../lib/updates";
import type { FinderExtensionStatus } from "../types";
import { cleanError } from "../utils";

interface Props {
  onClose: () => void;
}

function finderPresentation(status: FinderExtensionStatus | null) {
  if (!status) return { label: "正在检测", tone: "neutral", description: "正在读取系统扩展注册状态…" };
  if (!status.supported) return { label: "无需设置", tone: "neutral", description: "Finder 扩展仅适用于 macOS。" };
  if (status.enabled && status.matchesCurrentApp) {
    return { label: "已启用", tone: "success", description: "右键菜单已连接到当前运行的 AZip。" };
  }
  if (status.installed && !status.matchesCurrentApp) {
    return { label: "路径异常", tone: "warning", description: "系统仍使用其他位置的 AZip 扩展，一键修复可切换到当前版本。" };
  }
  if (status.installed && !status.enabled) {
    return { label: "已停用", tone: "warning", description: "扩展已注册，但尚未在系统设置中启用。" };
  }
  return { label: "未注册", tone: "warning", description: "系统尚未注册 AZip Finder 扩展，可尝试一键修复。" };
}

export default function SettingsDialog({ onClose }: Props) {
  const [version, setVersion] = useState("");
  const [finderStatus, setFinderStatus] = useState<FinderExtensionStatus | null>(null);
  const [finderBusy, setFinderBusy] = useState<"loading" | "repair" | null>(null);
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);

  const loadFinderStatus = useCallback(async () => {
    setFinderBusy("loading");
    setError("");
    try {
      setFinderStatus(await getFinderExtensionStatus());
    } catch (reason) {
      setError(cleanError(reason));
    } finally {
      setFinderBusy(null);
    }
  }, []);

  useEffect(() => {
    void getVersion().then(setVersion).catch((reason) => setError(cleanError(reason)));
    void loadFinderStatus();
  }, [loadFinderStatus]);

  useEffect(() => {
    const listener = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [onClose]);

  async function repair() {
    setFinderBusy("repair");
    setError("");
    try {
      const result = await repairFinderExtension();
      setFinderStatus(result);
      if (!result.enabled) {
        setError(result.matchesCurrentApp
          ? "扩展已重新注册；如仍显示已停用，请在系统设置中手动启用 AZip Finder。"
          : "未能切换到当前应用，请确认 AZip 已完整安装，然后再试一次。");
      }
    } catch (reason) {
      setError(cleanError(reason));
    } finally {
      setFinderBusy(null);
    }
  }

  async function checkUpdates() {
    setChecking(true);
    setError("");
    setUpdateResult(null);
    try {
      setUpdateResult(await checkForUpdates(version));
    } catch (reason) {
      setError(cleanError(reason));
    } finally {
      setChecking(false);
    }
  }

  const finder = finderPresentation(finderStatus);

  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={(event) => {
      if (event.target === event.currentTarget) onClose();
    }}>
      <section className="extract-dialog settings-dialog" role="dialog" aria-modal="true" aria-label="AZip 设置">
        <header className="dialog-header">
          <div>
            <span className="dialog-eyebrow">AZip 偏好</span>
            <h2>设置</h2>
          </div>
          <button className="icon-button" onClick={onClose} aria-label="关闭设置"><X size={18} /></button>
        </header>
        <div className="settings-content">
          <section className="settings-section">
            <h3><Settings size={15} /> 应用与更新</h3>
            <div className="settings-app-row">
              <img src="/app-icon.png" alt="" />
              <div><strong>AZip</strong><span>当前版本 {version || "读取中…"}</span></div>
              <button className="button secondary" onClick={() => void checkUpdates()} disabled={!version || checking || !UPDATE_FEED_URL}>
                {checking ? <LoaderCircle size={14} className="spin" /> : <RefreshCw size={14} />}
                {checking ? "正在检查" : "检查更新"}
              </button>
            </div>
            {!UPDATE_FEED_URL && <p className="settings-hint">GitHub Releases 更新源尚未配置，当前可在此确认实际运行版本。</p>}
            {updateResult && (
              <div className={`update-result ${updateResult.hasUpdate ? "available" : ""}`} aria-live="polite">
                <CheckCircle2 size={17} />
                <div>
                  <strong>{updateResult.hasUpdate ? `发现新版本 ${updateResult.latestVersion}` : "当前已是最新版本"}</strong>
                  {updateResult.notes && <p>{updateResult.notes}</p>}
                </div>
                {updateResult.hasUpdate && <button className="button primary" onClick={() => void openExternalUrl(updateResult.downloadUrl)}><Download size={14} /> 下载更新</button>}
              </div>
            )}
          </section>

          <section className="settings-section">
            <h3><Wrench size={15} /> Finder 右键菜单</h3>
            <div className="finder-status-row">
              <span className={`settings-status ${finder.tone}`}>
                {finder.tone === "success" ? <CheckCircle2 size={15} /> : <AlertTriangle size={15} />}
                {finder.label}
              </span>
              <p>{finder.description}</p>
            </div>
            {finderStatus?.registeredPath && <div className="settings-path" title={finderStatus.registeredPath}>{finderStatus.registeredPath}</div>}
            <div className="settings-actions">
              <button className="button secondary" onClick={() => void loadFinderStatus()} disabled={finderBusy !== null}>
                <RefreshCw size={14} className={finderBusy === "loading" ? "spin" : ""} /> 刷新状态
              </button>
              <button className="button primary" onClick={() => void repair()} disabled={finderBusy !== null || !finderStatus?.supported}>
                {finderBusy === "repair" ? <LoaderCircle size={14} className="spin" /> : <Wrench size={14} />}
                {finderBusy === "repair" ? "正在修复" : "一键修复"}
              </button>
              <button className="button secondary" onClick={() => void openFinderExtensionSettings().catch((reason) => setError(cleanError(reason)))} disabled={!finderStatus?.supported}>系统设置</button>
            </div>
            <p className="settings-hint">若显示“已停用”，请在“系统设置 → 通用 → 登录项与扩展 → 文件提供程序”中启用 AZip Finder。</p>
          </section>
          {error && <div className="inline-error" role="alert">{error}</div>}
        </div>
        <footer className="dialog-footer"><button className="button secondary" onClick={onClose}>完成</button></footer>
      </section>
    </div>
  );
}
