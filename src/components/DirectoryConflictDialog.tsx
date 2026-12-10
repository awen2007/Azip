import { useEffect } from "react";
import { Copy, Folder } from "lucide-react";

interface PromptProps {
  path: string;
  onOverwrite: () => void;
  onCopy: () => void;
  onCancel: () => void;
}

export function DirectoryConflictPrompt({ path, onOverwrite, onCopy, onCancel }: PromptProps) {
  const name = path.split("/").filter(Boolean).at(-1) || path;
  return (
    <div className="directory-conflict-content">
      <div className="directory-conflict-icon"><Folder size={25} fill="currentColor" /></div>
      <h2>目标文件夹已存在</h2>
      <p>“{name}”已经存在。你希望如何处理这次解压？</p>
      <div className="directory-conflict-path" title={path}>{path}</div>
      <div className="directory-conflict-explanation">
        <span><strong>覆盖</strong>：替换同名文件，保留文件夹中的其他内容。</span>
        <span><strong>副本</strong>：保留现有内容，解压到新的可用文件夹。</span>
      </div>
      <footer className="dialog-footer directory-conflict-actions">
        <button autoFocus type="button" className="button secondary" onClick={onCancel}>取消</button>
        <button type="button" className="button secondary" onClick={onCopy}><Copy size={14} />副本</button>
        <button type="button" className="button primary" onClick={onOverwrite}>覆盖</button>
      </footer>
    </div>
  );
}

export default function DirectoryConflictDialog(props: PromptProps) {
  useEffect(() => {
    const listener = (event: KeyboardEvent) => {
      if (event.key === "Escape") props.onCancel();
    };
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [props.onCancel]);

  return (
    <div className="modal-backdrop" onMouseDown={(event) => {
      if (event.target === event.currentTarget) props.onCancel();
    }}>
      <section className="extract-dialog directory-conflict-dialog" role="alertdialog" aria-modal="true" aria-label="目标文件夹已存在">
        <DirectoryConflictPrompt {...props} />
      </section>
    </div>
  );
}
