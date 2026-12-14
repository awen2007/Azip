import { useCallback, useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FileArchive,
  LoaderCircle,
  RefreshCw,
  RotateCcw,
  Settings,
  Wrench,
  X,
} from "lucide-react";
import {
  applyFileAssociations,
  getFileAssociations,
  getFinderExtensionStatus,
  openExternalUrl,
  openFinderExtensionSettings,
  repairFinderExtension,
  restoreFileAssociations,
} from "../lib/archive";
import { checkForUpdates, UPDATE_FEED_URL, type UpdateCheckResult } from "../lib/updates";
import type { FileAssociationCatalog, FinderExtensionStatus } from "../types";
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

function associatedExtensions(catalog: FileAssociationCatalog) {
  return new Set(catalog.items.filter((item) => item.associated).map((item) => item.extension));
}

export default function SettingsDialog({ onClose }: Props) {
  const [version, setVersion] = useState("");
  const [finderStatus, setFinderStatus] = useState<FinderExtensionStatus | null>(null);
  const [finderBusy, setFinderBusy] = useState<"loading" | "repair" | null>(null);
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);
  const [associationCatalog, setAssociationCatalog] = useState<FileAssociationCatalog | null>(null);
  const [associationSelection, setAssociationSelection] = useState<Set<string>>(new Set());
  const [associationBusy, setAssociationBusy] = useState<"loading" | "apply" | "restore" | null>(null);
  const [associationNotice, setAssociationNotice] = useState("");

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

  const loadAssociations = useCallback(async () => {
    setAssociationBusy("loading");
    setError("");
    try {
      const catalog = await getFileAssociations();
      setAssociationCatalog(catalog);
      setAssociationSelection(associatedExtensions(catalog));
    } catch (reason) {
      setError(cleanError(reason));
    } finally {
      setAssociationBusy(null);
    }
  }, []);

  useEffect(() => {
    void getVersion().then(setVersion).catch((reason) => setError(cleanError(reason)));
    void loadFinderStatus();
    void loadAssociations();
  }, [loadFinderStatus, loadAssociations]);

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

  function toggleAssociation(extension: string) {
    setAssociationNotice("");
    setAssociationSelection((current) => {
      const next = new Set(current);
      if (next.has(extension)) next.delete(extension);
      else next.add(extension);
      return next;
    });
  }

  async function applyAssociations() {
    const requested = new Set(associationSelection);
    setAssociationBusy("apply");
    setError("");
    setAssociationNotice("");
    try {
      const catalog = await applyFileAssociations(Array.from(requested));
      setAssociationCatalog(catalog);
      setAssociationSelection(associatedExtensions(catalog));
      const unresolved = catalog.items.filter((item) => item.associated && !requested.has(item.extension));
      setAssociationNotice(unresolved.length
        ? `设置已应用；${unresolved.map((item) => `.${item.extension}`).join("、")} 没有原默认应用记录，因此仍由 AZip 打开。`
        : "文件关联设置已应用。");
    } catch (reason) {
      const message = cleanError(reason);
      try {
        const catalog = await getFileAssociations();
        setAssociationCatalog(catalog);
        setAssociationSelection(associatedExtensions(catalog));
      } catch {
        // Preserve the original operation error if the status refresh also fails.
      }
      setError(message);
    } finally {
      setAssociationBusy(null);
    }
  }

  async function restoreAssociations() {
    setAssociationBusy("restore");
    setError("");
    setAssociationNotice("");
    try {
      const catalog = await restoreFileAssociations();
      setAssociationCatalog(catalog);
      setAssociationSelection(associatedExtensions(catalog));
      const unresolved = catalog.items.filter((item) => item.associated);
      setAssociationNotice(unresolved.length
        ? `已恢复有记录的格式；${unresolved.map((item) => `.${item.extension}`).join("、")} 没有可恢复的原默认应用。`
        : "已恢复之前的默认应用。");
    } catch (reason) {
      setError(cleanError(reason));
    } finally {
      setAssociationBusy(null);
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
  const currentAssociations = associationCatalog ? associatedExtensions(associationCatalog) : new Set<string>();
  const associationDirty = Boolean(associationCatalog) && (
    currentAssociations.size !== associationSelection.size
    || Array.from(currentAssociations).some((extension) => !associationSelection.has(extension))
  );
  const canRestoreAssociations = Boolean(associationCatalog?.items.some((item) => item.canRestore));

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
            <h3><FileArchive size={15} /> 文件关联</h3>
            <p className="settings-hint association-intro">选择由 AZip 双击打开的格式。勾选后需点击“应用关联设置”，取消勾选会优先恢复之前的默认应用；系统可能要求确认更改。</p>
            {associationCatalog?.supported === false ? (
              <p className="settings-hint">当前平台的文件关联管理尚未支持。</p>
            ) : (
              <>
                <div className="association-toolbar">
                  <span>{associationCatalog ? `已关联 ${currentAssociations.size} / ${associationCatalog.items.length} 种格式` : "正在读取关联状态…"}</span>
                  <div>
                    <button className="association-choice-button" disabled={associationBusy !== null || !associationCatalog} onClick={() => {
                      setAssociationNotice("");
                      setAssociationSelection(new Set(associationCatalog?.items.map((item) => item.extension)));
                    }}>全选</button>
                    <button className="association-choice-button" disabled={associationBusy !== null || !associationCatalog} onClick={() => {
                      setAssociationNotice("");
                      setAssociationSelection(new Set());
                    }}>清空选择</button>
                  </div>
                </div>
                {associationCatalog && (
                  <div className="association-grid">
                    {associationCatalog.items.map((item) => (
                      <label className={`association-item ${item.associated ? "associated" : ""}`} key={item.extension} title={`${item.uti}\n${item.defaultHandler || "系统未设置默认应用"}`}>
                        <input
                          type="checkbox"
                          checked={associationSelection.has(item.extension)}
                          disabled={associationBusy !== null}
                          onChange={() => toggleAssociation(item.extension)}
                        />
                        <strong>{item.extension === "001" ? ".001（ZIP/7Z 分卷）" : `.${item.extension}`}</strong>
                        <span>{item.defaultAppName || item.defaultHandler || "系统未设置"}</span>
                      </label>
                    ))}
                  </div>
                )}
                <div className="settings-actions">
                  <button className="button primary" onClick={() => void applyAssociations()} disabled={associationBusy !== null || !associationDirty}>
                    {associationBusy === "apply" ? <LoaderCircle size={14} className="spin" /> : <CheckCircle2 size={14} />}
                    {associationBusy === "apply" ? "正在应用" : "应用关联设置"}
                  </button>
                  <button className="button secondary" onClick={() => void restoreAssociations()} disabled={associationBusy !== null || !canRestoreAssociations}>
                    {associationBusy === "restore" ? <LoaderCircle size={14} className="spin" /> : <RotateCcw size={14} />}
                    {associationBusy === "restore" ? "正在恢复" : "恢复之前"}
                  </button>
                </div>
                {associationNotice && <div className="association-notice" role="status">{associationNotice}</div>}
                <p className="settings-hint">每个格式下方显示当前默认应用。Linux 的 .001 使用 ZIP/7Z 分卷专用类型；macOS 会关联所有 .001，其他文件会提示无法识别。若某格式从未记录过其他默认应用，取消关联后可能仍显示 AZip。</p>
              </>
            )}
          </section>

          {finderStatus?.supported && <section className="settings-section">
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
          </section>}
          {error && <div className="inline-error" role="alert">{error}</div>}
        </div>
        <footer className="dialog-footer"><button className="button secondary" onClick={onClose}>完成</button></footer>
      </section>
    </div>
  );
}
