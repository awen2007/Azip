export interface ArchiveEntry {
  id: string;
  name: string;
  path: string;
  size: number;
  compressedSize: number;
  modified: number | null;
  isDir: boolean;
  encrypted: boolean;
}

export interface ArchiveInfo {
  path: string;
  name: string;
  format: string;
  entries: ArchiveEntry[];
  totalSize: number;
  compressedSize: number;
  usedPassword: boolean;
  isSplit: boolean;
  volumeCount: number;
}

export type ConflictPolicy = "overwrite" | "skip" | "rename";
export type DirectoryPolicy = "prompt" | "overwrite" | "copy";

export interface ExtractProgress {
  stage: "preparing" | "extracting" | "finished";
  currentFile: string;
  processedBytes: number;
  totalBytes: number;
  completedFiles: number;
  totalFiles: number;
  percent: number;
}

export interface ExtractSummary {
  destination: string;
  extractedFiles: number;
  skippedFiles: number;
  processedBytes: number;
}

export type CompressionFormat = "zip" | "7z" | "tar.gz";

export interface CompressProgress {
  stage: "preparing" | "compressing" | "splitting" | "finished";
  currentFile: string;
  processedBytes: number;
  totalBytes: number;
  completedFiles: number;
  totalFiles: number;
  percent: number;
}

export interface CompressSummary {
  path: string;
  compressedFiles: number;
  sourceBytes: number;
  compressedBytes: number;
  volumeCount: number;
  isSplit: boolean;
}

export interface FinderRequest {
  id: string;
  action: "extract" | "compress";
  paths: string[];
}

export interface FinderExtensionStatus {
  supported: boolean;
  installed: boolean;
  enabled: boolean;
  matchesCurrentApp: boolean;
  registeredPath: string | null;
  expectedPath: string | null;
}

export interface FileAssociationItem {
  extension: string;
  uti: string;
  defaultHandler: string | null;
  defaultAppName: string | null;
  associated: boolean;
  canRestore: boolean;
}

export interface FileAssociationCatalog {
  supported: boolean;
  items: FileAssociationItem[];
}

export interface RecentArchive {
  path: string;
  name: string;
  format: string;
  openedAt: number;
}
