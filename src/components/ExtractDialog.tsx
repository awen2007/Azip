import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Check,
  ChevronRight,
  Eye,
  EyeOff,
  FolderOpen,
  LoaderCircle,
  LockKeyhole,
  X,
} from "lucide-react";
import { cancelExtract, extractArchive } from "../lib/archive";
import { DirectoryConflictPrompt } from "./DirectoryConflictDialog";
import ProgressBar, { normalizePercent } from "./ProgressBar";
import type {
  ArchiveInfo,
  ConflictPolicy,
  DirectoryPolicy,
  ExtractProgress,
  ExtractSummary,
} from "../types";
import { formatBytes } from "../utils";

interface Props {
  archive: ArchiveInfo;
  selectedIds: string[];
  initialPassword: string;
  onClose: () => void;
  onDone: (summary: ExtractSummary) => void;
}

function defaultDestination(path: string) {
  return path.slice(0, Math.max(path.lastIndexOf("/"), 0)) || "/";
}

export default function ExtractDialog({
  archive,
  selectedIds,
  initialPassword,
  onClose,
  onDone,
}: Props) {
  const [destination, setDestination] = useState(() => defaultDestination(archive.path));
  const [smartExtract, setSmartExtract] = useState(true);
  const [scope, setScope] = useState<"all" | "selected">("all");
  const [policy, setPolicy] = useState<ConflictPolicy>("rename");
  const [password, setPassword] = useState(initialPassword);
  const [showPassword, setShowPassword] = useState(false);
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState("");
  const [progress, setProgress] = useState<ExtractProgress | null>(null);
  const [taskId, setTaskId] = useState("");
  const [passwordRequired, setPasswordRequired] = useState(
    archive.entries.some((entry) => entry.encrypted) || archive.usedPassword,
  );
  const [directoryConflict, setDirectoryConflict] = useState<string | null>(null);
  const selectedSize = useMemo(
    () => archive.entries.filter((entry) => selectedIds.includes(entry.id) && !entry.isDir).reduce((sum, entry) => sum + entry.size, 0),
    [archive, selectedIds],
  );

  useEffect(() => {
    const listener = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !running) {
        if (directoryConflict) setDirectoryConflict(null);
        else onClose();
      }
    };
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [directoryConflict, onClose, running]);

  async function chooseDestination() {
    const chosen = await open({
      directory: true,
      multiple: false,
      defaultPath: destination,
      title: "选择解压位置",
    });
    if (typeof chosen === "string") setDestination(chosen);
  }

  async function start(directoryPolicy: DirectoryPolicy = "prompt") {
    if (!destination.trim()) {
      setError("请选择解压位置");
      return;
    }
    const id = crypto.randomUUID();
    setTaskId(id);
    setDirectoryConflict(null);
    setRunning(true);
    setError("");
    setProgress(null);
    try {
      const summary = await extractArchive({
        taskId: id,
        path: archive.path,
        destination: destination.trim(),
        smartExtract,
        entryIds: scope === "selected" ? selectedIds : undefined,
        password: password || undefined,
        conflictPolicy: policy,
        directoryPolicy,
        onProgress: setProgress,
      });
      onDone(summary);
    } catch (reason) {
      const message = String(reason);
      if (message.includes("CANCELLED")) {
        onClose();
      } else {
        if (message.startsWith("DESTINATION_EXISTS: ")) {
          setDirectoryConflict(message.slice("DESTINATION_EXISTS: ".length));
        } else {
          if (message.includes("PASSWORD_REQUIRED") || message.includes("INVALID_PASSWORD")) {
            setPasswordRequired(true);
          }
          setError(message.replace(/^(INVALID_PASSWORD|PASSWORD_REQUIRED):\s*/, ""));
        }
        setRunning(false);
      }
    }
  }

  async function cancel() {
    if (!taskId) return;
    setCancelling(true);
    try {
      await cancelExtract(taskId);
    } finally {
      setCancelling(false);
    }
  }

  const percent = normalizePercent(progress?.percent);

  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={(event) => {
      if (event.target === event.currentTarget && !running) {
        if (directoryConflict) setDirectoryConflict(null);
        else onClose();
      }
    }}>
      <section className={`extract-dialog ${running ? "is-running" : ""}`} role={directoryConflict ? "alertdialog" : "dialog"} aria-modal="true" aria-label={running ? "正在解压" : directoryConflict ? "目标文件夹已存在" : "解压设置"}>
        {!running ? (
          directoryConflict ? (
            <DirectoryConflictPrompt
              path={directoryConflict}
              onCancel={() => setDirectoryConflict(null)}
              onCopy={() => void start("copy")}
              onOverwrite={() => void start("overwrite")}
            />
          ) : (
          <>
            <header className="dialog-header">
              <div>
                <span className="dialog-eyebrow">{archive.format} 压缩包</span>
                <h2>解压“{archive.name}”</h2>
              </div>
              <button className="icon-button" onClick={onClose} aria-label="关闭"><X size={18} /></button>
            </header>
            <div className="dialog-content">
              <label className="field-label">解压到</label>
              <div className="destination-picker">
                <FolderOpen size={17} />
                <input value={destination} onChange={(event) => setDestination(event.target.value)} spellCheck={false} />
                <button type="button" onClick={() => setDestination("~/Desktop")} title="解压到桌面">桌面</button>
                <button type="button" onClick={chooseDestination}>选择…</button>
              </div>
              <label className="smart-extract-row">
                <input type="checkbox" checked={smartExtract} onChange={(event) => setSmartExtract(event.target.checked)} />
                <span>
                  <strong>智能解压</strong>
                  <small>多个顶层项目时，自动创建以压缩包命名的文件夹；已有单一顶层目录时不重复创建</small>
                </span>
              </label>

              <label className="field-label">解压内容</label>
              <div className="segmented-control scope-control">
                <button className={scope === "all" ? "active" : ""} onClick={() => setScope("all")}>
                  全部文件 <span>{archive.entries.filter((entry) => !entry.isDir).length}</span>
                </button>
                <button disabled={selectedIds.length === 0} className={scope === "selected" ? "active" : ""} onClick={() => setScope("selected")}>
                  仅所选 <span>{selectedIds.length} · {formatBytes(selectedSize)}</span>
                </button>
              </div>

              {passwordRequired && (
                <>
                  <label className="field-label" htmlFor="extract-password">压缩包密码</label>
                  <div className="password-field">
                    <LockKeyhole size={16} />
                    <input id="extract-password" type={showPassword ? "text" : "password"} value={password} onChange={(event) => setPassword(event.target.value)} placeholder="输入密码" autoFocus />
                    <button className="icon-button" onClick={() => setShowPassword((value) => !value)} aria-label={showPassword ? "隐藏密码" : "显示密码"}>
                      {showPassword ? <EyeOff size={16} /> : <Eye size={16} />}
                    </button>
                  </div>
                </>
              )}

              <div className="policy-row">
                <div>
                  <span className="field-label">遇到同名文件</span>
                  <p>自动重命名可保留目标位置中的现有文件</p>
                </div>
                <select value={policy} onChange={(event) => setPolicy(event.target.value as ConflictPolicy)}>
                  <option value="rename">自动重命名</option>
                  <option value="skip">跳过</option>
                  <option value="overwrite">覆盖</option>
                </select>
              </div>
              {error && <div className="inline-error" role="alert">{error}</div>}
            </div>
            <footer className="dialog-footer">
              <button className="button secondary" onClick={onClose}>取消</button>
              <button className="button primary" onClick={() => void start()} disabled={scope === "selected" && selectedIds.length === 0}>
                开始解压 <ChevronRight size={16} />
              </button>
            </footer>
          </>
          )
        ) : (
          <div className="progress-content">
            <div className="progress-symbol"><LoaderCircle size={28} className={cancelling ? "" : "spin"} /></div>
            <span className="dialog-eyebrow">{cancelling ? "正在安全停止" : "正在解压"}</span>
            <h2>{Math.floor(percent)}<small>%</small></h2>
            <p className="current-file" title={progress?.currentFile}>{cancelling ? "正在完成当前读写操作…" : progress?.currentFile || "正在准备文件…"}</p>
            <ProgressBar percent={percent} />
            <div className="progress-meta">
              <span>{formatBytes(progress?.processedBytes ?? 0)}{progress?.totalBytes ? ` / ${formatBytes(progress.totalBytes)}` : ""}</span>
              <span>{progress?.completedFiles ?? 0} / {progress?.totalFiles ?? 0} 个文件</span>
            </div>
            <button className="button secondary cancel-task" onClick={cancel} disabled={cancelling}>取消解压</button>
            <p className="safe-note"><Check size={13} /> 文件先写入临时副本，完成后再移至目标位置</p>
          </div>
        )}
      </section>
    </div>
  );
}
