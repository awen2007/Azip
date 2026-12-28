import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Archive,
  ArchiveRestore,
  ArrowLeft,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  Clock3,
  File,
  FileArchive,
  FileCode2,
  FileImage,
  FileText,
  Folder,
  FolderOpen,
  HardDrive,
  LockKeyhole,
  LoaderCircle,
  PanelLeftClose,
  PanelLeftOpen,
  PackagePlus,
  Search,
  Settings,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import CompressDialog from "./components/CompressDialog";
import DirectoryConflictDialog from "./components/DirectoryConflictDialog";
import ExtractDialog from "./components/ExtractDialog";
import ProgressBar, { normalizePercent } from "./components/ProgressBar";
import SettingsDialog from "./components/SettingsDialog";
import { extractArchive, openArchive, openArchiveEntry, openDestination, showInFinder, takeFinderRequests, takeOpenedArchives } from "./lib/archive";
import type { ArchiveEntry, ArchiveInfo, CompressSummary, DirectoryPolicy, ExtractSummary, FinderRequest, RecentArchive } from "./types";
import { baseName, cleanError, fileKind, formatBytes, formatDate } from "./utils";

interface Row {
  key: string;
  name: string;
  path: string;
  size: number;
  compressedSize: number;
  modified: number | null;
  isDir: boolean;
  encrypted: boolean;
  ids: string[];
}

interface FolderNode {
  name: string;
  path: string;
  children: FolderNode[];
}

type SortKey = "name" | "size" | "compressedSize" | "modified";

const isLinuxDesktop = typeof navigator !== "undefined" && navigator.userAgent.includes("Linux");

function EntryIcon({ entry, size = 18 }: { entry: Pick<Row, "name" | "isDir">; size?: number }) {
  if (entry.isDir) return <Folder size={size} className="folder-icon" fill="currentColor" />;
  const extension = entry.name.split(".").pop()?.toLowerCase();
  if (["png", "jpg", "jpeg", "gif", "webp", "svg", "heic"].includes(extension || "")) return <FileImage size={size} className="image-icon" />;
  if (["txt", "md", "pdf", "doc", "docx", "rtf"].includes(extension || "")) return <FileText size={size} className="text-icon" />;
  if (["js", "ts", "tsx", "rs", "py", "json", "html", "css", "swift"].includes(extension || "")) return <FileCode2 size={size} className="code-icon" />;
  return <File size={size} className="file-icon" />;
}

function FolderTreeItem({
  node,
  depth,
  current,
  expanded,
  onNavigate,
  onToggle,
}: {
  node: FolderNode;
  depth: number;
  current: string;
  expanded: Set<string>;
  onNavigate: (path: string) => void;
  onToggle: (path: string) => void;
}) {
  const isOpen = expanded.has(node.path);
  return (
    <>
      <div className={`tree-row ${current === node.path ? "active" : ""}`} style={{ paddingLeft: 10 + depth * 15 }}>
        <button className="tree-disclosure" onClick={() => onToggle(node.path)} aria-label={isOpen ? "收起文件夹" : "展开文件夹"}>
          {node.children.length > 0 ? isOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} /> : <span />}
        </button>
        <button className="tree-label" onClick={() => onNavigate(node.path)}>
          <Folder size={16} fill="currentColor" />
          <span>{node.name}</span>
        </button>
      </div>
      {isOpen && node.children.map((child) => (
        <FolderTreeItem key={child.path} node={child} depth={depth + 1} current={current} expanded={expanded} onNavigate={onNavigate} onToggle={onToggle} />
      ))}
    </>
  );
}

function buildFolderTree(entries: ArchiveEntry[]) {
  const paths = new Set<string>();
  for (const entry of entries) {
    const parts = entry.path.replace(/\\/g, "/").split("/").filter(Boolean);
    const length = entry.isDir ? parts.length : parts.length - 1;
    for (let index = 1; index <= length; index += 1) paths.add(parts.slice(0, index).join("/"));
  }
  const root: FolderNode = { name: "", path: "", children: [] };
  const nodes = new Map<string, FolderNode>([["", root]]);
  for (const path of [...paths].sort()) {
    const parts = path.split("/");
    const node: FolderNode = { name: parts.at(-1) || path, path, children: [] };
    nodes.set(path, node);
    const parent = nodes.get(parts.slice(0, -1).join("/")) || root;
    parent.children.push(node);
  }
  const sortNodes = (node: FolderNode) => {
    node.children.sort((a, b) => a.name.localeCompare(b.name, "zh-CN"));
    node.children.forEach(sortNodes);
  };
  sortNodes(root);
  return root.children;
}

function parentFolder(path: string) {
  return path.split("/").slice(0, -1).join("/");
}

export default function App() {
  const [archive, setArchive] = useState<ArchiveInfo | null>(null);
  const [archivePassword, setArchivePassword] = useState("");
  const [loading, setLoading] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [currentFolder, setCurrentFolder] = useState("");
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<{ key: SortKey; ascending: boolean }>({ key: "name", ascending: true });
  const [sidebarVisible, setSidebarVisible] = useState(true);
  const [extractVisible, setExtractVisible] = useState(false);
  const [compressSources, setCompressSources] = useState<string[] | null>(null);
  const [passwordPrompt, setPasswordPrompt] = useState<{ path: string; message: string } | null>(null);
  const [directoryConflict, setDirectoryConflict] = useState<{ archivePath: string; destination: string } | null>(null);
  const [settingsVisible, setSettingsVisible] = useState(false);
  const [password, setPassword] = useState("");
  const [toast, setToast] = useState<{ message: string; path?: string; kind?: "file" | "directory"; progress?: number } | null>(null);
  const [recent, setRecent] = useState<RecentArchive[]>(() => {
    try {
      return JSON.parse(localStorage.getItem("azip.recent") || "[]");
    } catch {
      return [];
    }
  });
  const searchRef = useRef<HTMLInputElement>(null);

  const loadArchive = useCallback(async (path: string, suppliedPassword?: string) => {
    setLoading(true);
    setToast(null);
    try {
      const result = await openArchive(path, suppliedPassword);
      setArchive(result);
      setArchivePassword(suppliedPassword || "");
      setCurrentFolder("");
      setSelected(new Set());
      setExpanded(new Set(result.entries.filter((entry) => entry.isDir).map((entry) => entry.path)));
      setSearch("");
      setPasswordPrompt(null);
      setPassword("");
      setRecent((items) => {
        const next = [
          { path: result.path, name: result.name, format: result.format, openedAt: Date.now() },
          ...items.filter((item) => item.path !== result.path),
        ].slice(0, 6);
        localStorage.setItem("azip.recent", JSON.stringify(next));
        return next;
      });
    } catch (reason) {
      const message = cleanError(reason);
      if (message.includes("PASSWORD_REQUIRED") || message.includes("INVALID_PASSWORD")) {
        setPasswordPrompt({ path, message: suppliedPassword ? "密码不正确，请重试" : "此压缩包已加密，请输入密码以读取内容" });
      } else {
        setToast({ message });
      }
    } finally {
      setLoading(false);
    }
  }, []);

  const openEntry = useCallback(async (entryId: string, name: string) => {
    if (!archive) return;
    setToast({ message: `正在准备 ${name}…` });
    try {
      await openArchiveEntry(archive.path, entryId, archivePassword || undefined);
      setToast({ message: `已用系统默认应用打开 ${name}；修改不会写回压缩包` });
    } catch (reason) {
      const message = cleanError(reason);
      if (message.includes("PASSWORD_REQUIRED") || message.includes("INVALID_PASSWORD")) {
        setToast(null);
        setPassword("");
        setPasswordPrompt({ path: archive.path, message: "密码不正确或需要密码，请输入后重新打开文件" });
      } else {
        setToast({ message });
      }
    }
  }, [archive, archivePassword]);

  const quickExtract = useCallback(async (path: string, directoryPolicy: DirectoryPolicy = "prompt") => {
    setLoading(true);
    setCompressSources(null);
    setDirectoryConflict(null);
    setToast({ message: "正在智能解压… 0%", progress: 0 });
    try {
      const summary = await extractArchive({
        taskId: crypto.randomUUID(),
        path,
        destination: parentFolder(path) || "/",
        smartExtract: true,
        conflictPolicy: "rename",
        directoryPolicy,
        onProgress: (progress) => {
          const percent = normalizePercent(progress.percent);
          setToast({ message: `正在智能解压… ${Math.floor(percent)}%`, progress: percent });
        },
      });
      setToast({
        message: `已解压 ${summary.extractedFiles} 个文件，保存到 ${summary.destination}`,
        path: summary.destination,
        kind: "directory",
      });
      void openDestination(summary.destination).catch(() => undefined);
    } catch (reason) {
      const message = cleanError(reason);
      if (message.startsWith("DESTINATION_EXISTS: ")) {
        setDirectoryConflict({ archivePath: path, destination: message.slice("DESTINATION_EXISTS: ".length) });
        setToast(null);
      } else if (message.includes("PASSWORD_REQUIRED") || message.includes("INVALID_PASSWORD")) {
        setToast(null);
        await loadArchive(path);
      } else {
        setToast({ message });
      }
    } finally {
      setLoading(false);
    }
  }, [loadArchive]);

  const chooseArchive = useCallback(async () => {
    const path = await open({
      multiple: false,
      title: "打开压缩包",
      filters: [{
        name: "压缩包",
        extensions: ["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "tzst", "jar", "ipa", "apk", "cbz", "001"],
      }],
    });
    if (typeof path === "string") await loadArchive(path);
  }, [loadArchive]);

  const chooseCompression = useCallback(async () => {
    const paths = await open({
      multiple: true,
      title: "选择要压缩的文件",
    });
    if (Array.isArray(paths) && paths.length > 0) setCompressSources(paths);
  }, []);

  const handleFinderRequest = useCallback((request: FinderRequest) => {
    if (request.action === "compress") {
      setExtractVisible(false);
      setCompressSources(request.paths);
      return;
    }
    void (async () => {
      for (const path of request.paths) await quickExtract(path);
    })();
  }, [quickExtract]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    const consumeRequests = () => {
      void takeFinderRequests().then((requests) => requests.forEach(handleFinderRequest));
    };
    consumeRequests();
    listen<FinderRequest[]>("azip:finder-request", (event) => event.payload.forEach(handleFinderRequest)).then((dispose) => { unlisten = dispose; });
    return () => unlisten?.();
  }, [handleFinderRequest]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    getCurrentWindow().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "over") setDragging(true);
      if (payload.type === "leave") setDragging(false);
      if (payload.type === "drop") {
        setDragging(false);
        const path = payload.paths[0];
        if (path) void loadArchive(path);
      }
    }).then((dispose) => { unlisten = dispose; });
    return () => unlisten?.();
  }, [loadArchive]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    const consumeOpenedFiles = () => {
      void takeOpenedArchives().then((paths) => {
        if (paths[0]) void loadArchive(paths[0]);
      });
    };
    consumeOpenedFiles();
    listen<string[]>("azip:opened", consumeOpenedFiles).then((dispose) => { unlisten = dispose; });
    return () => unlisten?.();
  }, [loadArchive]);

  useEffect(() => {
    if (!toast || toast.progress !== undefined) return;
    const timeout = window.setTimeout(() => setToast(null), toast.path ? 8000 : 5000);
    return () => window.clearTimeout(timeout);
  }, [toast]);

  useEffect(() => {
    const listener = (event: KeyboardEvent) => {
      const command = event.metaKey || event.ctrlKey;
      if (command && event.key.toLowerCase() === "o") {
        event.preventDefault();
        void chooseArchive();
      }
      if (command && event.key.toLowerCase() === "a" && archive) {
        event.preventDefault();
        setSelected(new Set(archive.entries.map((entry) => entry.id)));
      }
      if (event.key === "Escape" && !passwordPrompt) setSelected(new Set());
      if (event.key === "/" && archive) {
        event.preventDefault();
        searchRef.current?.focus();
      }
    };
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [archive, chooseArchive, passwordPrompt]);

  const tree = useMemo(() => archive ? buildFolderTree(archive.entries) : [], [archive]);
  const rows = useMemo<Row[]>(() => {
    if (!archive) return [];
    let result: Row[] = [];
    if (search.trim()) {
      const query = search.trim().toLowerCase();
      result = archive.entries.filter((entry) => !entry.isDir && entry.path.toLowerCase().includes(query)).map((entry) => ({
        key: entry.id,
        name: entry.name,
        path: entry.path,
        size: entry.size,
        compressedSize: entry.compressedSize,
        modified: entry.modified,
        isDir: false,
        encrypted: entry.encrypted,
        ids: [entry.id],
      }));
    } else {
      const folders = new Map<string, Row>();
      for (const entry of archive.entries) {
        const parts = entry.path.replace(/\\/g, "/").split("/").filter(Boolean);
        const count = entry.isDir ? parts.length : parts.length - 1;
        for (let index = 1; index <= count; index += 1) {
          const path = parts.slice(0, index).join("/");
          if (parentFolder(path) !== currentFolder || folders.has(path)) continue;
          const descendants = archive.entries.filter((candidate) => candidate.path === path || candidate.path.startsWith(`${path}/`));
          folders.set(path, {
            key: `folder:${path}`,
            name: parts[index - 1],
            path,
            size: descendants.filter((item) => !item.isDir).reduce((sum, item) => sum + item.size, 0),
            compressedSize: descendants.filter((item) => !item.isDir).reduce((sum, item) => sum + item.compressedSize, 0),
            modified: descendants.find((item) => item.path === path)?.modified || null,
            isDir: true,
            encrypted: descendants.some((item) => item.encrypted),
            ids: descendants.map((item) => item.id),
          });
        }
      }
      const files = archive.entries.filter((entry) => !entry.isDir && parentFolder(entry.path) === currentFolder).map((entry) => ({
        key: entry.id,
        name: entry.name,
        path: entry.path,
        size: entry.size,
        compressedSize: entry.compressedSize,
        modified: entry.modified,
        isDir: false,
        encrypted: entry.encrypted,
        ids: [entry.id],
      }));
      result = [...folders.values(), ...files];
    }
    return result.sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      let comparison = 0;
      if (sort.key === "name") comparison = a.name.localeCompare(b.name, "zh-CN", { numeric: true });
      else if (sort.key === "modified") comparison = (a.modified || 0) - (b.modified || 0);
      else comparison = a[sort.key] - b[sort.key];
      return sort.ascending ? comparison : -comparison;
    });
  }, [archive, currentFolder, search, sort]);

  const selectedEntries = useMemo(() => archive?.entries.filter((entry) => selected.has(entry.id)) || [], [archive, selected]);
  const selectedSize = selectedEntries.filter((entry) => !entry.isDir).reduce((sum, entry) => sum + entry.size, 0);
  const visibleIds = rows.flatMap((row) => row.ids);
  const allVisibleSelected = visibleIds.length > 0 && visibleIds.every((id) => selected.has(id));

  function navigate(path: string) {
    setCurrentFolder(path);
    setSelected(new Set());
    setSearch("");
    if (path) setExpanded((items) => new Set(items).add(path));
  }

  function toggleSelection(ids: string[]) {
    setSelected((current) => {
      const next = new Set(current);
      const allSelected = ids.every((id) => next.has(id));
      ids.forEach((id) => allSelected ? next.delete(id) : next.add(id));
      return next;
    });
  }

  function updateSort(key: SortKey) {
    setSort((current) => ({ key, ascending: current.key === key ? !current.ascending : true }));
  }

  function closeArchive() {
    setArchive(null);
    setArchivePassword("");
    setSelected(new Set());
    setSearch("");
    setCurrentFolder("");
  }

  function extractionDone(summary: ExtractSummary) {
    setExtractVisible(false);
    setToast({
      message: `已解压 ${summary.extractedFiles} 个文件${summary.skippedFiles ? `，跳过 ${summary.skippedFiles} 个` : ""}，保存到 ${summary.destination}`,
      path: summary.destination,
      kind: "directory",
    });
    void openDestination(summary.destination).catch(() => undefined);
  }

  function compressionDone(summary: CompressSummary) {
    setCompressSources(null);
    setToast({
      message: summary.isSplit
        ? `已压缩 ${summary.compressedFiles} 个文件，生成 ${summary.volumeCount} 个分卷，保存到 ${summary.path}`
        : `已压缩 ${summary.compressedFiles} 个文件，保存到 ${summary.path}`,
      path: summary.path,
      kind: "file",
    });
    void showInFinder(summary.path).catch(() => undefined);
  }

  const breadcrumbs = currentFolder ? currentFolder.split("/") : [];

  return (
    <div className={`app-shell ${dragging ? "is-dragging" : ""}`}>
      <header className="titlebar" data-tauri-drag-region="deep">
        <div className="traffic-light-space" />
        {archive ? (
          <>
            <div className="toolbar-leading">
              <button className="icon-button" onClick={() => setSidebarVisible((value) => !value)} aria-label="切换目录侧栏">
                {sidebarVisible ? <PanelLeftClose size={18} /> : <PanelLeftOpen size={18} />}
              </button>
              <button className="icon-button" onClick={closeArchive} aria-label="返回启动页"><ArrowLeft size={18} /></button>
            </div>
            <div className="window-title">
              <FileArchive size={15} />
              <span>{archive.name}</span>
              <span className="format-pill">{archive.format}{archive.isSplit ? ` · ${archive.volumeCount} 卷` : ""}</span>
            </div>
            <div className="toolbar-actions">
              <button className="icon-button" onClick={() => setSettingsVisible(true)} aria-label="打开设置" title="设置"><Settings size={17} /></button>
              <button className="toolbar-button" onClick={chooseArchive}><FolderOpen size={16} /><span>打开</span></button>
              <button className="toolbar-button" onClick={chooseCompression}><PackagePlus size={16} /><span>压缩</span></button>
              <button className="toolbar-button accent" onClick={() => setExtractVisible(true)}><ArchiveRestore size={17} /><span>解压</span></button>
            </div>
          </>
        ) : (
          <>
            <div className="welcome-brand"><img src="/app-icon.png" alt="" /><strong>AZip</strong></div>
            <div className="window-title">安全、轻巧的压缩与解压工具</div>
            <div className="toolbar-actions">
              <button className="icon-button" onClick={() => setSettingsVisible(true)} aria-label="打开设置" title="设置"><Settings size={17} /></button>
              <button className="toolbar-button" onClick={chooseCompression}><PackagePlus size={16} /><span>新建压缩</span></button>
              <button className="toolbar-button welcome-open" onClick={chooseArchive}><FolderOpen size={16} /><span>打开压缩包</span></button>
            </div>
          </>
        )}
      </header>

      {!archive ? (
        <main className="welcome-view">
          <section className="welcome-main">
            <div className="welcome-copy">
              <span className="release-badge"><Sparkles size={13} /> {isLinuxDesktop ? "Linux 桌面版" : "macOS 原生体验"}</span>
              <h1>压缩与解压，<br /><span>就是这么简单。</span></h1>
              <p>无需完整解压即可浏览内容，也可以将文件<br />快速压缩为 ZIP、7Z 或 TAR.GZ。</p>
            </div>
            <button className={`drop-zone ${loading ? "loading" : ""}`} onClick={chooseArchive} disabled={loading}>
              <div className="drop-icon"><ArchiveRestore size={30} /></div>
              <strong>{loading ? "正在读取压缩包…" : "将压缩包拖到这里"}</strong>
              <span>或点击选择文件</span>
              <kbd>{isLinuxDesktop ? "Ctrl O" : "⌘ O"}</kbd>
            </button>
            <div className="format-list">
              {["ZIP", "7Z", "RAR", "TAR", "GZ", "BZ2", "XZ", "ZST"].map((format) => <span key={format}>{format}</span>)}
            </div>
            {recent.length > 0 && (
              <section className="recent-section">
                <div className="section-heading"><h2>最近打开</h2><Clock3 size={15} /></div>
                <div className="recent-list">
                  {recent.map((item) => (
                    <button key={item.path} onClick={() => loadArchive(item.path)}>
                      <span className="recent-icon"><FileArchive size={20} /></span>
                      <span className="recent-copy"><strong>{item.name}</strong><small>{item.path}</small></span>
                      <span className="format-pill">{item.format}</span>
                      <ChevronRight size={16} />
                    </button>
                  ))}
                </div>
              </section>
            )}
          </section>
          <aside className="welcome-aside">
            <div className="aside-art">
              <div className="art-card card-back"><FileText size={28} /></div>
              <div className="art-card card-middle"><FileImage size={28} /></div>
              <div className="art-card card-front"><Archive size={38} /><span>ZIP</span></div>
              <div className="art-check"><Check size={18} /></div>
            </div>
            <h2>你的文件，始终由你掌控</h2>
            <p>所有操作均在本机完成，不上传文件，不保存密码。</p>
            <ul>
              <li><ShieldCheck size={17} /><span><strong>安全路径检查</strong><small>阻止恶意路径与链接逃逸</small></span></li>
              <li><ArchiveRestore size={17} /><span><strong>按需解压</strong><small>支持多选和部分内容提取</small></span></li>
              <li><HardDrive size={17} /><span><strong>可靠写入</strong><small>覆盖、跳过或自动重命名</small></span></li>
            </ul>
          </aside>
        </main>
      ) : (
        <main className="archive-view">
          {sidebarVisible && (
            <aside className="archive-sidebar">
              <div className="sidebar-caption">压缩包内容</div>
              <button className={`archive-root ${currentFolder === "" ? "active" : ""}`} onClick={() => navigate("")}>
                <FileArchive size={17} /><span>{archive.name}</span>
              </button>
              <div className="tree-container">
                {tree.map((node) => (
                  <FolderTreeItem key={node.path} node={node} depth={0} current={currentFolder} expanded={expanded} onNavigate={navigate} onToggle={(path) => setExpanded((items) => {
                    const next = new Set(items);
                    if (next.has(path)) next.delete(path); else next.add(path);
                    return next;
                  })} />
                ))}
              </div>
              <div className="sidebar-summary">
                <span>{archive.entries.filter((entry) => !entry.isDir).length} 个文件</span>
                <strong>{formatBytes(archive.totalSize)}</strong>
              </div>
            </aside>
          )}
          <section className="archive-content">
            <div className="navigation-bar">
              <div className="breadcrumbs">
                <button className="icon-button" disabled={!currentFolder} onClick={() => navigate(parentFolder(currentFolder))} aria-label="上一级"><ArrowUp size={17} /></button>
                <button onClick={() => navigate("")}>{archive.name}</button>
                {breadcrumbs.map((part, index) => (
                  <span key={part + index}><ChevronRight size={13} /><button onClick={() => navigate(breadcrumbs.slice(0, index + 1).join("/"))}>{part}</button></span>
                ))}
              </div>
              <div className="archive-search"><Search size={15} /><input ref={searchRef} value={search} onChange={(event) => setSearch(event.target.value)} placeholder="搜索压缩包" /><kbd>/</kbd>{search && <button onClick={() => setSearch("")}><X size={13} /></button>}</div>
            </div>
            <div className="file-table" role="grid" aria-label="压缩包文件列表">
              <div className="file-table-header" role="row">
                <div className="check-column"><input type="checkbox" checked={allVisibleSelected} onChange={() => toggleSelection(visibleIds)} aria-label="选择当前列表" /></div>
                {([
                  ["name", "名称"],
                  ["size", "大小"],
                  ["compressedSize", "压缩后"],
                  ["modified", "修改日期"],
                ] as [SortKey, string][]).map(([key, label]) => (
                  <button key={key} className={`column-${key}`} onClick={() => updateSort(key)}>{label}{sort.key === key && (sort.ascending ? <ChevronDown size={12} /> : <ChevronRight size={12} />)}</button>
                ))}
              </div>
              <div className="file-table-body">
                {rows.map((row) => {
                  const isSelected = row.ids.length > 0 && row.ids.every((id) => selected.has(id));
                  return (
                    <div key={row.key} className={`file-row ${isSelected ? "selected" : ""}`} role="row" tabIndex={0} onClick={(event) => {
                      if (event.metaKey || event.ctrlKey) toggleSelection(row.ids);
                      else setSelected(new Set(row.ids));
                    }} onDoubleClick={() => {
                      if (row.isDir) navigate(row.path);
                      else if (row.ids[0]) void openEntry(row.ids[0], row.name);
                    }} onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        if (row.isDir) navigate(row.path);
                        else if (row.ids[0]) void openEntry(row.ids[0], row.name);
                      }
                      if (event.key === " ") { event.preventDefault(); toggleSelection(row.ids); }
                    }}>
                      <div className="check-column"><input type="checkbox" checked={isSelected} onChange={() => toggleSelection(row.ids)} onClick={(event) => event.stopPropagation()} aria-label={`选择${row.name}`} /></div>
                      <div className="file-name-cell" title={row.isDir ? row.path : `${row.path}\n双击用系统默认应用打开`}><EntryIcon entry={row} /><span>{row.name}</span>{row.encrypted && <LockKeyhole size={12} className="lock-icon" />}{search && <small>{parentFolder(row.path)}</small>}</div>
                      <div className="column-size">{row.isDir ? "—" : formatBytes(row.size)}</div>
                      <div className="column-compressedSize">{formatBytes(row.compressedSize, true)}</div>
                      <div className="column-modified">{formatDate(row.modified)}</div>
                    </div>
                  );
                })}
                {rows.length === 0 && <div className="empty-list"><Search size={26} /><strong>{search ? "没有匹配的文件" : "此文件夹为空"}</strong><span>{search ? "尝试使用其他关键词搜索" : ""}</span></div>}
              </div>
            </div>
            <footer className="statusbar">
              <div>{selected.size > 0 ? <><strong>已选择 {selectedEntries.filter((entry) => !entry.isDir).length} 个文件</strong><span>{formatBytes(selectedSize)}</span><button onClick={() => setExtractVisible(true)}>解压所选</button></> : <span>{rows.length} 个项目</span>}</div>
              <div><span>{archive.format} · {formatBytes(archive.compressedSize)}</span><button className="icon-button" onClick={() => showInFinder(archive.path)} title="在文件管理器中显示压缩包"><FolderOpen size={15} /></button></div>
            </footer>
          </section>
        </main>
      )}

      {settingsVisible && <SettingsDialog onClose={() => setSettingsVisible(false)} />}

      {compressSources && (
        <CompressDialog initialPaths={compressSources} onClose={() => setCompressSources(null)} onDone={compressionDone} />
      )}

      {extractVisible && archive && (
        <ExtractDialog archive={archive} selectedIds={[...selected]} initialPassword={archivePassword} onClose={() => setExtractVisible(false)} onDone={extractionDone} />
      )}

      {directoryConflict && (
        <DirectoryConflictDialog
          path={directoryConflict.destination}
          onCancel={() => setDirectoryConflict(null)}
          onCopy={() => void quickExtract(directoryConflict.archivePath, "copy")}
          onOverwrite={() => void quickExtract(directoryConflict.archivePath, "overwrite")}
        />
      )}

      {passwordPrompt && (
        <div className="modal-backdrop">
          <form className="password-dialog" onSubmit={(event) => { event.preventDefault(); void loadArchive(passwordPrompt.path, password); }}>
            <div className="password-dialog-icon"><LockKeyhole size={23} /></div>
            <h2>需要压缩包密码</h2>
            <p>{passwordPrompt.message}</p>
            <strong title={passwordPrompt.path}>{baseName(passwordPrompt.path)}</strong>
            <input autoFocus type="password" value={password} onChange={(event) => setPassword(event.target.value)} placeholder="输入密码" />
            <div><button type="button" className="button secondary" onClick={() => { setPasswordPrompt(null); setPassword(""); }}>取消</button><button className="button primary" disabled={loading || !password}>打开压缩包</button></div>
          </form>
        </div>
      )}

      {toast && (
        <div className={`toast ${toast.progress !== undefined ? "has-progress" : ""}`} role="status">
          <div className="toast-icon">{toast.progress !== undefined ? <LoaderCircle size={16} className="spin" /> : <Check size={16} />}</div>
          <div className="toast-content">
            <span title={toast.path}>{toast.message}</span>
            {toast.progress !== undefined && <ProgressBar percent={toast.progress} />}
          </div>
          {toast.path && <button onClick={() => void (toast.kind === "file" ? showInFinder(toast.path!) : openDestination(toast.path!))}>{toast.kind === "file" ? "查看压缩包" : "查看结果"}</button>}
          <button className="icon-button" onClick={() => setToast(null)} aria-label="关闭通知" disabled={toast.progress !== undefined}><X size={15} /></button>
        </div>
      )}

      {dragging && <div className="drag-overlay"><div><ArchiveRestore size={42} /><strong>松开以打开压缩包</strong><span>支持 ZIP、7Z、RAR、TAR 及常见压缩格式</span></div></div>}
    </div>
  );
}
