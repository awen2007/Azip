import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  ArchiveInfo,
  CompressionFormat,
  CompressProgress,
  CompressSummary,
  ConflictPolicy,
  DirectoryPolicy,
  ExtractProgress,
  ExtractSummary,
  FinderRequest,
  FinderExtensionStatus,
  FileAssociationCatalog,
} from "../types";

export function openArchive(path: string, password?: string) {
  return invoke<ArchiveInfo>("open_archive", { path, password });
}

export function extractArchive(options: {
  taskId: string;
  path: string;
  destination: string;
  smartExtract: boolean;
  entryIds?: string[];
  password?: string;
  conflictPolicy: ConflictPolicy;
  directoryPolicy?: DirectoryPolicy;
  onProgress: (progress: ExtractProgress) => void;
}) {
  const channel = new Channel<ExtractProgress>();
  channel.onmessage = options.onProgress;
  return invoke<ExtractSummary>("extract_archive", {
    taskId: options.taskId,
    path: options.path,
    destination: options.destination,
    smartExtract: options.smartExtract,
    entryIds: options.entryIds,
    password: options.password,
    conflictPolicy: options.conflictPolicy,
    directoryPolicy: options.directoryPolicy || "prompt",
    onProgress: channel,
  });
}

export function compressPaths(options: {
  paths: string[];
  destination: string;
  format: CompressionFormat;
  password?: string;
  volumeSize?: number;
  onProgress: (progress: CompressProgress) => void;
}) {
  const channel = new Channel<CompressProgress>();
  channel.onmessage = options.onProgress;
  return invoke<CompressSummary>("compress_paths", {
    paths: options.paths,
    destination: options.destination,
    format: options.format,
    password: options.password,
    volumeSize: options.volumeSize,
    onProgress: channel,
  });
}

export function cancelExtract(taskId: string) {
  return invoke<void>("cancel_extract", { taskId });
}

export function openArchiveEntry(path: string, entryId: string, password?: string) {
  return invoke<string>("open_archive_entry", { path, entryId, password });
}

export function showInFinder(path: string) {
  return invoke<void>("show_in_finder", { path });
}

export function openDestination(path: string) {
  return invoke<void>("open_destination", { path });
}

export function takeOpenedArchives() {
  return invoke<string[]>("take_opened_archives");
}

export function takeFinderRequests() {
  return invoke<FinderRequest[]>("take_finder_requests");
}

export function getFinderExtensionStatus() {
  return invoke<FinderExtensionStatus>("finder_extension_status");
}

export function repairFinderExtension() {
  return invoke<FinderExtensionStatus>("repair_finder_extension");
}

export function openFinderExtensionSettings() {
  return invoke<void>("open_finder_extension_settings");
}

export function getFileAssociations() {
  return invoke<FileAssociationCatalog>("file_associations");
}

export function applyFileAssociations(extensions: string[]) {
  return invoke<FileAssociationCatalog>("apply_file_associations", { extensions });
}

export function restoreFileAssociations() {
  return invoke<FileAssociationCatalog>("restore_file_associations");
}

export function openExternalUrl(url: string) {
  return invoke<void>("open_external_url", { url });
}
