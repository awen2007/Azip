export function formatBytes(bytes: number, compact = false) {
  if (!Number.isFinite(bytes) || bytes <= 0) return compact ? "—" : "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / 1024 ** index;
  const digits = index === 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(digits)} ${units[index]}`;
}

export function formatDate(timestamp: number | null) {
  if (!timestamp) return "—";
  return new Intl.DateTimeFormat("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(new Date(timestamp * 1000));
}

export function fileKind(name: string) {
  const extension = name.includes(".") ? name.split(".").pop()?.toUpperCase() : "";
  return extension || "文件";
}

export function baseName(path: string) {
  return path.split("/").pop() || path;
}

export function cleanError(reason: unknown) {
  return String(reason).replace(/^Error:\s*/i, "");
}
