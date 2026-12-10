import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  Check,
  ChevronRight,
  Eye,
  EyeOff,
  File,
  FolderOpen,
  LoaderCircle,
  LockKeyhole,
  Plus,
  X,
} from "lucide-react";
import { compressPaths } from "../lib/archive";
import ProgressBar, { normalizePercent } from "./ProgressBar";
import type { CompressionFormat, CompressProgress, CompressSummary } from "../types";
import { baseName, cleanError, formatBytes } from "../utils";

interface Props {
  initialPaths: string[];
  onClose: () => void;
  onDone: (summary: CompressSummary) => void;
}

function parentPath(path: string) {
  return path.slice(0, Math.max(path.lastIndexOf("/"), 0)) || "/";
}

function defaultOutput(paths: string[], format: CompressionFormat) {
  const first = paths[0] || "Archive";
  const stem = baseName(first).replace(/\.[^.]+$/, "") || "Archive";
  return `${parentPath(first)}/${stem}.${format}`;
}

export default function CompressDialog({ initialPaths, onClose, onDone }: Props) {
  const [paths, setPaths] = useState(initialPaths);
  const [format, setFormat] = useState<CompressionFormat>("zip");
  const [destination, setDestination] = useState(() => defaultOutput(initialPaths, "zip"));
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [splitEnabled, setSplitEnabled] = useState(false);
  const [volumeSize, setVolumeSize] = useState("100");
  const [volumeUnit, setVolumeUnit] = useState<"MB" | "GB">("MB");
  const [running, setRunning] = useState(false);
  const [error, setError] = useState("");
  const [progress, setProgress] = useState<CompressProgress | null>(null);

  useEffect(() => {
    const listener = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !running) onClose();
    };
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [onClose, running]);

  async function addPaths(directory: boolean) {
    const chosen = await open({
      directory,
      multiple: true,
      defaultPath: paths[0] ? parentPath(paths[0]) : undefined,
      title: directory ? "选择要压缩的文件夹" : "选择要压缩的文件",
    });
    if (Array.isArray(chosen)) {
      setPaths((current) => [...new Set([...current, ...chosen])]);
    } else if (typeof chosen === "string") {
      setPaths((current) => [...new Set([...current, chosen])]);
    }
  }

  async function chooseDestination() {
    const chosen = await save({
      defaultPath: destination,
      title: "保存压缩包",
      filters: [{ name: format.toUpperCase(), extensions: format === "tar.gz" ? ["tar.gz", "tgz"] : [format] }],
    });
    if (chosen) setDestination(chosen);
  }

  function changeFormat(value: CompressionFormat) {
    setFormat(value);
    setDestination((current) => current.replace(/\.(tar\.gz|tgz|zip|7z)$/i, `.${value}`));
  }

  async function start() {
    if (paths.length === 0) {
      setError("请选择要压缩的文件或文件夹");
      return;
    }
    if (!destination.trim()) {
      setError("请选择压缩包保存位置");
      return;
    }
    let volumeSizeBytes: number | undefined;
    if (format !== "tar.gz" && splitEnabled) {
      const amount = Number(volumeSize);
      const maximum = volumeUnit === "MB" ? 1024 * 1024 : 1024;
      if (!Number.isInteger(amount) || amount < 1 || amount > maximum) {
        setError(`每卷大小需为 1–${maximum} ${volumeUnit} 的整数`);
        return;
      }
      volumeSizeBytes = amount * (volumeUnit === "MB" ? 1024 * 1024 : 1024 * 1024 * 1024);
    }
    setRunning(true);
    setError("");
    setProgress(null);
    try {
      const summary = await compressPaths({
        paths,
        destination: destination.trim(),
        format,
        password: format === "tar.gz" ? undefined : password || undefined,
        volumeSize: format === "tar.gz" ? undefined : volumeSizeBytes,
        onProgress: setProgress,
      });
      onDone(summary);
    } catch (reason) {
      setRunning(false);
      setError(cleanError(reason));
    }
  }

  const percent = normalizePercent(progress?.percent);

  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={(event) => {
      if (event.target === event.currentTarget && !running) onClose();
    }}>
      <section className="extract-dialog compress-dialog" role="dialog" aria-modal="true" aria-label={running ? "正在压缩" : "压缩设置"}>
        {!running ? (
          <>
            <header className="dialog-header">
              <div>
                <span className="dialog-eyebrow">新建压缩包</span>
                <h2>压缩 {paths.length} 个项目</h2>
              </div>
              <button className="icon-button" onClick={onClose} aria-label="关闭"><X size={18} /></button>
            </header>
            <div className="dialog-content">
              <label className="field-label">压缩内容</label>
              <div className="source-list">
                {paths.map((path) => (
                  <div className="source-row" key={path} title={path}>
                    <File size={15} />
                    <span>{baseName(path)}</span>
                    <button className="icon-button" onClick={() => setPaths((current) => current.filter((item) => item !== path))} aria-label={`移除${baseName(path)}`}><X size={13} /></button>
                  </div>
                ))}
                {paths.length === 0 && <div className="source-empty">请添加文件或文件夹</div>}
              </div>
              <div className="source-actions">
                <button onClick={() => void addPaths(false)}><Plus size={13} /> 添加文件</button>
                <button onClick={() => void addPaths(true)}><Plus size={13} /> 添加文件夹</button>
              </div>

              <label className="field-label">压缩格式</label>
              <div className="segmented-control compress-format">
                <button className={format === "zip" ? "active" : ""} onClick={() => changeFormat("zip")}>ZIP <span>通用兼容</span></button>
                <button className={format === "7z" ? "active" : ""} onClick={() => changeFormat("7z")}>7Z <span>更高压缩率</span></button>
                <button className={format === "tar.gz" ? "active" : ""} onClick={() => changeFormat("tar.gz")}>TAR.GZ <span>跨平台打包</span></button>
              </div>

              <label className="field-label">保存为</label>
              <div className="destination-picker">
                <FolderOpen size={17} />
                <input value={destination} onChange={(event) => setDestination(event.target.value)} spellCheck={false} />
                <button type="button" onClick={chooseDestination}>位置…</button>
              </div>

              {format !== "tar.gz" && (
                <div className="split-settings">
                  <div className="split-header">
                    <label className="split-toggle">
                      <input type="checkbox" checked={splitEnabled} onChange={(event) => setSplitEnabled(event.target.checked)} />
                      <span>分卷压缩</span>
                    </label>
                    {splitEnabled && (
                      <div className="volume-size-control">
                        <input type="number" min="1" max={volumeUnit === "MB" ? 1024 * 1024 : 1024} step="1" value={volumeSize} onChange={(event) => setVolumeSize(event.target.value)} aria-label="每卷大小" />
                        <select value={volumeUnit} onChange={(event) => setVolumeUnit(event.target.value as "MB" | "GB")} aria-label="每卷大小单位">
                          <option value="MB">MB</option>
                          <option value="GB">GB</option>
                        </select>
                      </div>
                    )}
                  </div>
                  {splitEnabled && <p>每卷指定大小，生成 .{format}.001、.{format}.002…，请保留全部分卷。</p>}
                </div>
              )}

              {format === "tar.gz" ? (
                <p className="safe-note">TAR.GZ 格式不支持密码加密</p>
              ) : (
                <>
                  <label className="field-label" htmlFor="compress-password">密码（可选）</label>
                  <div className="password-field">
                    <LockKeyhole size={16} />
                    <input id="compress-password" type={showPassword ? "text" : "password"} value={password} onChange={(event) => setPassword(event.target.value)} placeholder={format === "zip" ? "使用 AES-256 加密" : "加密文件与文件名"} />
                    <button className="icon-button" onClick={() => setShowPassword((value) => !value)} aria-label={showPassword ? "隐藏密码" : "显示密码"}>
                      {showPassword ? <EyeOff size={16} /> : <Eye size={16} />}
                    </button>
                  </div>
                </>
              )}
              {error && <div className="inline-error" role="alert">{error}</div>}
            </div>
            <footer className="dialog-footer">
              <button className="button secondary" onClick={onClose}>取消</button>
              <button className="button primary" onClick={start} disabled={paths.length === 0}>
                开始压缩 <ChevronRight size={16} />
              </button>
            </footer>
          </>
        ) : (
          <div className="progress-content">
            <div className="progress-symbol"><LoaderCircle size={28} className="spin" /></div>
            <span className="dialog-eyebrow">正在压缩为 {format.toUpperCase()}</span>
            <h2>{Math.floor(percent)}<small>%</small></h2>
            <p className="current-file" title={progress?.currentFile}>{progress?.currentFile || "正在收集文件…"}</p>
            <ProgressBar percent={percent} />
            <div className="progress-meta">
              <span>{formatBytes(progress?.processedBytes ?? 0)}{progress?.totalBytes ? ` / ${formatBytes(progress.totalBytes)}` : ""}</span>
              <span>{progress?.completedFiles ?? 0} / {progress?.totalFiles ?? 0} 个文件</span>
            </div>
            <p className="safe-note"><Check size={13} /> 压缩完成后才会生成正式文件</p>
          </div>
        )}
      </section>
    </div>
  );
}
