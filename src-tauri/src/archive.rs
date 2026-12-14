use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sevenz_rust2::{ArchiveReader, Password};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use crate::progress::ProgressChannel;
use unrar_rs::{RarArchive, RarError};
use zip::ZipArchive;

// UnRAR source code may be used in any software to handle
// RAR archives without limitations free of charge, but cannot be
// used to develop RAR (WinRAR) compatible archiver and to
// re-create RAR compression algorithm, which is proprietary.
// Distribution of modified UnRAR source code in separate form
// or as a part of other software is permitted, provided that
// full text of this paragraph, starting from "UnRAR source code"
// words, is included in license, or in documentation if license
// is not available, and in source code comments of resulting package.

const COPY_BUFFER_SIZE: usize = 128 * 1024;
const SEVEN_Z_MEMORY_LIMIT_KB: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub compressed_size: u64,
    pub modified: Option<i64>,
    pub is_dir: bool,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInfo {
    pub path: String,
    pub name: String,
    pub format: String,
    pub entries: Vec<ArchiveEntry>,
    pub total_size: u64,
    pub compressed_size: u64,
    pub used_password: bool,
    pub is_split: bool,
    pub volume_count: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    Overwrite,
    Skip,
    Rename,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectoryPolicy {
    Prompt,
    Overwrite,
    Copy,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractProgress {
    pub stage: String,
    pub current_file: String,
    pub processed_bytes: u64,
    pub total_bytes: u64,
    pub completed_files: usize,
    pub total_files: usize,
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractSummary {
    pub destination: String,
    pub extracted_files: usize,
    pub skipped_files: usize,
    pub processed_bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("PASSWORD_REQUIRED: 此压缩包需要密码")]
    PasswordRequired,
    #[error("INVALID_PASSWORD: 密码不正确，或压缩包数据已损坏")]
    InvalidPassword,
    #[error("CANCELLED: 解压已取消")]
    Cancelled,
    #[error("DESTINATION_EXISTS: {0}")]
    DestinationExists(String),
    #[error("不支持的压缩格式或编码：{0}")]
    Unsupported(String),
    #[error("压缩包包含不安全路径：{0}")]
    UnsafePath(String),
    #[error("{0}")]
    Message(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Gz,
    Bz2,
    Xz,
    Zst,
}

impl Format {
    fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZ => "7Z",
            Self::Rar => "RAR",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::TarXz => "TAR.XZ",
            Self::TarZst => "TAR.ZST",
            Self::Gz => "GZIP",
            Self::Bz2 => "BZIP2",
            Self::Xz => "XZ",
            Self::Zst => "ZSTD",
        }
    }

    fn is_tar(self) -> bool {
        matches!(
            self,
            Self::Tar | Self::TarGz | Self::TarBz2 | Self::TarXz | Self::TarZst
        )
    }

    fn is_single(self) -> bool {
        matches!(self, Self::Gz | Self::Bz2 | Self::Xz | Self::Zst)
    }
}

fn detect_format(path: &Path) -> Result<Format, ArchiveError> {
    let mut file = File::open(path)?;
    let mut header = [0_u8; 512];
    let count = file.read(&mut header)?;
    let bytes = &header[..count];
    let lower = path.to_string_lossy().to_lowercase();

    if bytes.starts_with(&[0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c]) {
        return Ok(Format::SevenZ);
    }
    if bytes.starts_with(&[0x52, 0x61, 0x72, 0x21, 0x1a, 0x07, 0x00])
        || bytes.starts_with(&[0x52, 0x61, 0x72, 0x21, 0x1a, 0x07, 0x01, 0x00])
    {
        return Ok(Format::Rar);
    }
    if bytes.starts_with(&[0x50, 0x4b, 0x03, 0x04])
        || bytes.starts_with(&[0x50, 0x4b, 0x05, 0x06])
        || bytes.starts_with(&[0x50, 0x4b, 0x07, 0x08])
    {
        return Ok(Format::Zip);
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Format::TarGz
        } else {
            Format::Gz
        });
    }
    if bytes.starts_with(b"BZh") {
        return Ok(
            if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") || lower.ends_with(".tbz") {
                Format::TarBz2
            } else {
                Format::Bz2
            },
        );
    }
    if bytes.starts_with(&[0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00]) {
        return Ok(if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
            Format::TarXz
        } else {
            Format::Xz
        });
    }
    if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return Ok(if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
            Format::TarZst
        } else {
            Format::Zst
        });
    }
    if bytes.len() > 262 && (&bytes[257..262] == b"ustar" || lower.ends_with(".tar")) {
        return Ok(Format::Tar);
    }
    Err(ArchiveError::Unsupported(
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    ))
}

fn split_declaration(path: &Path) -> Result<Option<Format>, ArchiveError> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let lower = name.to_lowercase();
    let Some((base, volume)) = lower.rsplit_once('.') else {
        return Ok(None);
    };
    if volume.is_empty() || !volume.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok(None);
    }
    let declared = if base.ends_with(".zip") {
        Some(Format::Zip)
    } else if base.ends_with(".7z") {
        Some(Format::SevenZ)
    } else {
        None
    };
    let Some(format) = declared else {
        return Err(ArchiveError::Unsupported(format!(
            "{name}；仅支持 ZIP/7Z 的 .001 分卷，其他数字后缀文件无法识别"
        )));
    };
    if volume != "001" {
        return Err(ArchiveError::Message(format!(
            "请从第一卷“{base}.001”打开，不能直接打开第 {volume} 卷"
        )));
    }
    Ok(Some(format))
}

struct SplitReader {
    paths: Vec<PathBuf>,
    lengths: Vec<u64>,
    starts: Vec<u64>,
    total_size: u64,
    position: u64,
    file: File,
    current_volume: usize,
}

impl SplitReader {
    fn open(first: &Path) -> Result<Self, ArchiveError> {
        let file_name = first.file_name().unwrap_or_default().to_string_lossy();
        let base = file_name
            .strip_suffix(".001")
            .ok_or_else(|| ArchiveError::Message("分卷文件名必须以 .001 结尾".into()))?;
        if base.is_empty() {
            return Err(ArchiveError::Message("无法识别分卷文件名".into()));
        }
        let parent = first.parent().unwrap_or_else(|| Path::new("."));
        let mut volumes = BTreeMap::from([(1_usize, first.to_path_buf())]);
        for item in fs::read_dir(parent)? {
            let path = item?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let Some(suffix) = name
                .strip_prefix(&*base)
                .and_then(|value| value.strip_prefix('.'))
            else {
                continue;
            };
            if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let Ok(index) = suffix.parse::<usize>() else {
                continue;
            };
            if index < 2 {
                continue;
            }
            if volumes.insert(index, path).is_some() {
                return Err(ArchiveError::Message(format!(
                    "发现重复的第 {index} 卷，请检查分卷文件名"
                )));
            }
        }

        let last = volumes.keys().next_back().copied().unwrap_or(1);
        let mut paths = Vec::with_capacity(last);
        for index in 1..=last {
            let path = volumes.remove(&index).ok_or_else(|| {
                ArchiveError::Message(format!(
                    "缺少分卷“{base}.{index:03}”，请将同一组全部分卷放在同一目录"
                ))
            })?;
            paths.push(path);
        }

        let mut lengths = Vec::with_capacity(paths.len());
        let mut starts = Vec::with_capacity(paths.len());
        let mut total_size = 0_u64;
        for path in &paths {
            let metadata = fs::metadata(path)?;
            if !metadata.is_file() || metadata.len() == 0 {
                return Err(ArchiveError::Message(format!(
                    "分卷“{}”不存在、为空或不是普通文件",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )));
            }
            starts.push(total_size);
            total_size = total_size
                .checked_add(metadata.len())
                .ok_or_else(|| ArchiveError::Message("分卷总大小超出系统支持范围".into()))?;
            lengths.push(metadata.len());
        }
        let file = File::open(&paths[0])?;
        Ok(Self {
            paths,
            lengths,
            starts,
            total_size,
            position: 0,
            file,
            current_volume: 0,
        })
    }

    fn volume_count(&self) -> usize {
        self.paths.len()
    }

    fn volume_for_position(&self, position: u64) -> usize {
        self.starts
            .partition_point(|start| *start <= position)
            .saturating_sub(1)
            .min(self.paths.len() - 1)
    }

    fn move_to(&mut self, position: u64) -> io::Result<()> {
        let volume = self.volume_for_position(position);
        if volume != self.current_volume {
            self.file = File::open(&self.paths[volume])?;
            self.current_volume = volume;
        }
        self.file
            .seek(SeekFrom::Start(position - self.starts[volume]))?;
        self.position = position;
        Ok(())
    }
}

impl Read for SplitReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.position >= self.total_size {
            return Ok(0);
        }
        let volume = self.volume_for_position(self.position);
        if volume != self.current_volume {
            self.move_to(self.position)?;
        }
        let offset = self.position - self.starts[self.current_volume];
        let remaining = self.lengths[self.current_volume] - offset;
        let count = remaining.min(buffer.len() as u64) as usize;
        let read = self.file.read(&mut buffer[..count])?;
        if read == 0 && count > 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!(
                    "分卷“{}”已损坏或被截断",
                    self.paths[self.current_volume].to_string_lossy()
                ),
            ));
        }
        self.position = self
            .position
            .checked_add(read as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "分卷读取位置溢出"))?;
        Ok(read)
    }
}

impl Seek for SplitReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let target = match position {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(value) => i128::from(self.position) + i128::from(value),
            SeekFrom::End(value) => i128::from(self.total_size) + i128::from(value),
        };
        if target < 0 || target > i128::from(u64::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "无效的分卷读取位置",
            ));
        }
        let target = target as u64;
        self.move_to(target)?;
        Ok(target)
    }
}

fn split_reader(path: &Path) -> Result<Option<SplitReader>, ArchiveError> {
    if split_declaration(path)?.is_some() {
        Ok(Some(SplitReader::open(path)?))
    } else {
        Ok(None)
    }
}

pub fn open_archive(path: PathBuf, password: Option<&str>) -> Result<ArchiveInfo, ArchiveError> {
    if !path.is_file() {
        return Err(ArchiveError::Message("文件不存在或不是普通文件".into()));
    }
    let declared = split_declaration(&path)?;
    let format = detect_format(&path)?;
    if declared.is_some_and(|expected| expected != format) {
        return Err(ArchiveError::Message(format!(
            "分卷后缀与真实格式不一致：文件名声明为 {}，实际为 {}",
            declared.unwrap().label(),
            format.label(),
        )));
    }
    let split = split_reader(&path)?;
    let compressed_size = split
        .as_ref()
        .map_or(path.metadata()?.len(), |reader| reader.total_size);
    let volume_count = split.as_ref().map_or(1, SplitReader::volume_count);
    let mut entries = match (format, split) {
        (Format::Zip, Some(reader)) => list_zip(BufReader::new(reader))?,
        (Format::Zip, None) => list_zip(BufReader::new(File::open(&path)?))?,
        (Format::SevenZ, Some(reader)) => list_seven_z(reader, password)?,
        (Format::SevenZ, None) => list_seven_z(File::open(&path)?, password)?,
        (Format::Rar, _) => list_rar(&path, password)?,
        (value, _) if value.is_tar() => list_tar(&path, value)?,
        (value, _) if value.is_single() => vec![single_entry(&path)],
        _ => unreachable!(),
    };
    entries.retain(|entry| !is_macos_metadata_path(&entry.path));
    let total_size = entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .map(|entry| entry.size)
        .sum();
    Ok(ArchiveInfo {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        format: format.label().into(),
        entries,
        total_size,
        compressed_size,
        used_password: password.is_some(),
        is_split: volume_count > 1 || declared.is_some(),
        volume_count,
    })
}

fn list_zip<R: Read + Seek>(reader: R) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let mut archive = ZipArchive::new(reader)?;
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index)?;
        let path_name = entry.name()?.replace('\\', "/");
        let modified = entry.last_modified().and_then(|date| {
            NaiveDate::from_ymd_opt(date.year().into(), date.month().into(), date.day().into())?
                .and_hms_opt(
                    date.hour().into(),
                    date.minute().into(),
                    date.second().into(),
                )
                .map(|value| value.and_utc().timestamp())
        });
        entries.push(ArchiveEntry {
            id: index.to_string(),
            name: entry_name(&path_name),
            path: path_name,
            size: entry.size(),
            compressed_size: entry.compressed_size(),
            modified,
            is_dir: entry.is_dir(),
            encrypted: entry.encrypted(),
        });
    }
    Ok(entries)
}

fn seven_reader<R: Read + Seek>(
    reader: R,
    password: Option<&str>,
) -> Result<ArchiveReader<R>, ArchiveError> {
    ArchiveReader::new_with_memory_limit(
        reader,
        Password::from(password.unwrap_or("")),
        SEVEN_Z_MEMORY_LIMIT_KB,
    )
    .map_err(|error| {
        let detail = error.to_string().to_lowercase();
        if detail.contains("password") || detail.contains("decrypt") {
            if password.is_some() {
                ArchiveError::InvalidPassword
            } else {
                ArchiveError::PasswordRequired
            }
        } else if password.is_some() {
            ArchiveError::InvalidPassword
        } else {
            ArchiveError::Message(format!("无法读取 7z 压缩包：{error}"))
        }
    })
}

fn list_seven_z<R: Read + Seek>(
    reader: R,
    password: Option<&str>,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let reader = seven_reader(reader, password)?;
    let has_encryption = reader.archive().blocks.iter().any(|block| {
        block
            .coders
            .iter()
            .any(|coder| coder.encoder_method_id() == [0x06, 0xf1, 0x07, 0x01])
    });
    Ok(reader
        .archive()
        .files
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let modified = if entry.has_last_modified_date {
                SystemTime::from(entry.last_modified_date)
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|value| value.as_secs() as i64)
            } else {
                None
            };
            ArchiveEntry {
                id: index.to_string(),
                name: entry_name(&entry.name),
                path: entry.name.replace('\\', "/"),
                size: entry.size,
                compressed_size: entry.compressed_size,
                modified,
                is_dir: entry.is_directory,
                encrypted: has_encryption || password.is_some(),
            }
        })
        .collect())
}

fn rar_reader(path: &Path, password: Option<&str>) -> Result<RarArchive, ArchiveError> {
    let file = File::open(path)?;
    match password {
        Some(password) => RarArchive::open_with_password(file, password),
        None => RarArchive::open(file),
    }
    .map_err(|error| map_rar_error(error, false, password.is_some()))
}

fn map_rar_error(error: RarError, encrypted_member: bool, password_supplied: bool) -> ArchiveError {
    let detail = error.to_string();
    match error {
        RarError::Io(error) => ArchiveError::Io(error),
        RarError::EncryptedArchive | RarError::EncryptedMember { .. } => {
            ArchiveError::PasswordRequired
        }
        RarError::InvalidPassword | RarError::WrongPassword { .. } => ArchiveError::InvalidPassword,
        RarError::DataCrcMismatch { .. }
        | RarError::Blake2Mismatch { .. }
        | RarError::PackedDataCrcMismatch { .. }
        | RarError::PackedDataBlake2Mismatch { .. }
            if encrypted_member && password_supplied =>
        {
            ArchiveError::InvalidPassword
        }
        RarError::UnsupportedCompression { .. }
        | RarError::UnsupportedEncryption { .. }
        | RarError::UnsupportedFilter { .. } => ArchiveError::Unsupported(detail),
        _ => ArchiveError::Message(format!("无法读取 RAR 压缩包：{detail}")),
    }
}

fn list_rar(path: &Path, password: Option<&str>) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let archive = rar_reader(path, password)?;
    let headers_encrypted = archive.metadata().is_encrypted;
    Ok(archive
        .entries()
        .enumerate()
        .map(|(index, entry)| {
            let path_name = entry.raw_name.replace('\\', "/");
            ArchiveEntry {
                id: index.to_string(),
                name: entry_name(&path_name),
                path: path_name,
                size: entry.unpacked_size.unwrap_or(0),
                compressed_size: entry.compressed_size,
                modified: entry.mtime.and_then(|value| {
                    value
                        .duration_since(UNIX_EPOCH)
                        .ok()
                        .map(|value| value.as_secs() as i64)
                }),
                is_dir: entry.is_directory,
                encrypted: headers_encrypted || entry.is_encrypted,
            }
        })
        .collect())
}

fn compressed_reader(path: &Path, format: Format) -> Result<Box<dyn Read>, ArchiveError> {
    let file = File::open(path)?;
    Ok(match format {
        Format::Tar => Box::new(BufReader::new(file)),
        Format::TarGz | Format::Gz => Box::new(flate2::read::GzDecoder::new(file)),
        Format::TarBz2 | Format::Bz2 => Box::new(bzip2::read::BzDecoder::new(file)),
        Format::TarXz | Format::Xz => Box::new(xz2::read::XzDecoder::new(file)),
        Format::TarZst | Format::Zst => Box::new(zstd::stream::read::Decoder::new(file)?),
        _ => return Err(ArchiveError::Unsupported(format.label().into())),
    })
}

fn list_tar(path: &Path, format: Format) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let mut archive = tar::Archive::new(compressed_reader(path, format)?);
    let mut result = Vec::new();
    for (index, item) in archive.entries()?.enumerate() {
        let entry = item?;
        let path_name = entry.path()?.to_string_lossy().replace('\\', "/");
        result.push(ArchiveEntry {
            id: index.to_string(),
            name: entry_name(&path_name),
            path: path_name,
            size: entry.size(),
            compressed_size: 0,
            modified: entry.header().mtime().ok().map(|value| value as i64),
            is_dir: entry.header().entry_type().is_dir(),
            encrypted: false,
        });
    }
    Ok(result)
}

fn single_entry(path: &Path) -> ArchiveEntry {
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    ArchiveEntry {
        id: "0".into(),
        name: name.clone(),
        path: name,
        size: 0,
        compressed_size: path.metadata().map(|value| value.len()).unwrap_or(0),
        modified: None,
        is_dir: false,
        encrypted: false,
    }
}

fn entry_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_string()
}

fn is_macos_metadata_path(name: &str) -> bool {
    name.replace('\\', "/")
        .split('/')
        .any(|component| component == "__MACOSX")
}

struct ProgressReporter {
    channel: ProgressChannel<ExtractProgress>,
    processed_bytes: u64,
    total_bytes: u64,
    completed_files: usize,
    total_files: usize,
    current_file: String,
    last_emit: Instant,
}

impl ProgressReporter {
    fn new(channel: ProgressChannel<ExtractProgress>, total_bytes: u64, total_files: usize) -> Self {
        let mut reporter = Self {
            channel,
            processed_bytes: 0,
            total_bytes,
            completed_files: 0,
            total_files,
            current_file: String::new(),
            last_emit: Instant::now() - std::time::Duration::from_secs(1),
        };
        reporter.emit("preparing", true);
        reporter
    }

    fn start_file(&mut self, name: &str) {
        self.current_file = name.into();
        self.emit("extracting", true);
    }

    fn advance(&mut self, count: usize) {
        self.processed_bytes = self.processed_bytes.saturating_add(count as u64);
        self.emit("extracting", false);
    }

    fn finish_file(&mut self) {
        self.completed_files += 1;
        self.emit("extracting", true);
    }

    fn skip_file(&mut self, size: u64) {
        self.processed_bytes = self.processed_bytes.saturating_add(size);
        self.completed_files += 1;
        self.emit("extracting", true);
    }

    fn emit(&mut self, stage: &str, force: bool) {
        if !force && self.last_emit.elapsed().as_millis() < 80 {
            return;
        }
        self.last_emit = Instant::now();
        let percent = if self.total_bytes == 0 {
            if self.total_files > 0 {
                self.completed_files as f64 * 100.0 / self.total_files as f64
            } else {
                0.0
            }
        } else {
            (self.processed_bytes as f64 * 100.0 / self.total_bytes as f64).min(100.0)
        };
        let _ = self.channel.send(ExtractProgress {
            stage: stage.into(),
            current_file: self.current_file.clone(),
            processed_bytes: self.processed_bytes,
            total_bytes: self.total_bytes,
            completed_files: self.completed_files,
            total_files: self.total_files,
            percent,
        });
    }
}

fn resolve_destination(destination: &str, archive_path: &Path) -> Result<PathBuf, ArchiveError> {
    let input = destination.trim();
    if input.is_empty() {
        return Err(ArchiveError::Message("请选择解压位置".into()));
    }
    if input.starts_with("file://") {
        return url::Url::parse(input)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .ok_or_else(|| ArchiveError::Message(format!("无法识别目标路径：{input}")));
    }
    let home = dirs::home_dir();
    if input == "~" || input.starts_with("~/") || input.starts_with("~\\") {
        let suffix = input.get(2..).unwrap_or("");
        return home
            .map(|path| {
                if input == "~" {
                    path
                } else {
                    path.join(suffix)
                }
            })
            .ok_or_else(|| ArchiveError::Message("无法确定用户主目录".into()));
    }
    if input.starts_with('~') {
        return Err(ArchiveError::Message(
            "暂不支持其他用户的主目录写法，请使用完整路径".into(),
        ));
    }
    let path = PathBuf::from(input);
    if path.is_absolute() {
        return Ok(path);
    }
    let special_folder = match input.to_lowercase().as_str() {
        "desktop" => Some("Desktop"),
        "downloads" => Some("Downloads"),
        "documents" => Some("Documents"),
        _ => None,
    };
    if let Some(folder) = special_folder {
        return home
            .map(|home| home.join(folder))
            .ok_or_else(|| ArchiveError::Message("无法确定用户主目录".into()));
    }
    archive_path
        .parent()
        .map(|parent| parent.join(&path))
        .ok_or_else(|| ArchiveError::Message(format!("请使用完整目标路径：{input}")))
}

fn single_root_directory(entries: &[ArchiveEntry]) -> Option<String> {
    let mut root: Option<String> = None;
    for entry in entries {
        let normalized = entry.path.replace('\\', "/");
        let mut components = normalized
            .split('/')
            .filter(|component| !component.is_empty());
        let first = components.next()?;
        if root.as_deref().is_some_and(|name| name != first) {
            return None;
        }
        if components.next().is_none() && !entry.is_dir {
            return None;
        }
        root = Some(first.into());
    }
    root
}

fn archive_folder_name(path: &Path) -> String {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let lower = name.to_lowercase();
    for suffix in [
        ".zip.001", ".7z.001", ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2",
        ".tbz", ".txz", ".tzst",
    ] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return name[..name.len() - suffix.len()].into();
        }
    }
    Path::new(&name)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn extract_archive(
    path: PathBuf,
    destination: PathBuf,
    smart_extract: bool,
    entry_ids: Option<Vec<String>>,
    password: Option<&str>,
    conflict_policy: ConflictPolicy,
    directory_policy: DirectoryPolicy,
    cancelled: Arc<AtomicBool>,
    channel: ProgressChannel<ExtractProgress>,
) -> Result<ExtractSummary, ArchiveError> {
    let mut destination = resolve_destination(&destination.to_string_lossy(), &path)?;
    let info = open_archive(path.clone(), password)?;
    let format = detect_format(&path)?;
    let creates_archive_folder = smart_extract && single_root_directory(&info.entries).is_none();
    if creates_archive_folder {
        let folder_name = archive_folder_name(&path);
        if folder_name.is_empty() {
            return Err(ArchiveError::Message(
                "无法根据压缩包名称创建目标文件夹".into(),
            ));
        }
        destination = destination.join(folder_name);
        if destination.exists() {
            match directory_policy {
                DirectoryPolicy::Prompt => {
                    return Err(ArchiveError::DestinationExists(
                        destination.to_string_lossy().into_owned(),
                    ));
                }
                DirectoryPolicy::Copy => destination = available_path(destination),
                DirectoryPolicy::Overwrite => {}
            }
        }
    }
    let conflict_policy =
        if creates_archive_folder && matches!(directory_policy, DirectoryPolicy::Overwrite) {
            ConflictPolicy::Overwrite
        } else {
            conflict_policy
        };
    let selected: Option<HashSet<String>> = entry_ids.map(|ids| ids.into_iter().collect());
    let included = |id: &str| selected.as_ref().is_none_or(|ids| ids.contains(id));
    let selected_entries: Vec<&ArchiveEntry> = info
        .entries
        .iter()
        .filter(|entry| included(&entry.id))
        .collect();
    let total_bytes = selected_entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .map(|entry| entry.size)
        .sum();
    let total_files = selected_entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .count();
    fs::create_dir_all(&destination).map_err(|error| {
        ArchiveError::Message(format!(
            "无法创建目标文件夹“{}”：{error}",
            destination.to_string_lossy()
        ))
    })?;
    if fs::symlink_metadata(&destination)?.file_type().is_symlink() {
        return Err(ArchiveError::UnsafePath(
            destination.to_string_lossy().into_owned(),
        ));
    }
    let destination = fs::canonicalize(&destination).map_err(|error| {
        ArchiveError::Message(format!(
            "无法访问目标文件夹“{}”：{error}",
            destination.to_string_lossy()
        ))
    })?;
    let mut reporter = ProgressReporter::new(channel, total_bytes, total_files);
    let mut summary = ExtractSummary {
        destination: destination.to_string_lossy().into_owned(),
        extracted_files: 0,
        skipped_files: 0,
        processed_bytes: 0,
    };

    match (format, split_reader(&path)?) {
        (Format::Zip, Some(reader)) => extract_zip(
            BufReader::new(reader),
            &destination,
            &selected,
            password,
            conflict_policy,
            &cancelled,
            &mut reporter,
            &mut summary,
        )?,
        (Format::Zip, None) => extract_zip(
            BufReader::new(File::open(&path)?),
            &destination,
            &selected,
            password,
            conflict_policy,
            &cancelled,
            &mut reporter,
            &mut summary,
        )?,
        (Format::SevenZ, Some(reader)) => extract_seven_z(
            reader,
            &destination,
            &selected,
            password,
            conflict_policy,
            &cancelled,
            &mut reporter,
            &mut summary,
        )?,
        (Format::SevenZ, None) => extract_seven_z(
            File::open(&path)?,
            &destination,
            &selected,
            password,
            conflict_policy,
            &cancelled,
            &mut reporter,
            &mut summary,
        )?,
        (Format::Rar, _) => extract_rar(
            &path,
            &destination,
            &selected,
            password,
            conflict_policy,
            &cancelled,
            &mut reporter,
            &mut summary,
        )?,
        (value, _) if value.is_tar() => extract_tar(
            &path,
            value,
            &destination,
            &selected,
            conflict_policy,
            &cancelled,
            &mut reporter,
            &mut summary,
        )?,
        (value, _) if value.is_single() => {
            check_cancelled(&cancelled)?;
            let entry = single_entry(&path);
            reporter.start_file(&entry.name);
            let mut reader = compressed_reader(&path, value)?;
            write_stream(
                &mut reader,
                &destination,
                Path::new(&entry.path),
                0,
                conflict_policy,
                &cancelled,
                &mut reporter,
                &mut summary,
            )?;
        }
        _ => unreachable!(),
    }
    reporter.emit("finished", true);
    summary.processed_bytes = reporter.processed_bytes;
    Ok(summary)
}

pub fn preview_archive_entry(
    path: PathBuf,
    entry_id: &str,
    password: Option<&str>,
) -> Result<(PathBuf, PathBuf), ArchiveError> {
    let info = open_archive(path.clone(), password)?;
    let entry = info
        .entries
        .iter()
        .find(|entry| entry.id == entry_id)
        .ok_or_else(|| ArchiveError::Message("压缩包中找不到要打开的文件".into()))?;
    if entry.is_dir {
        return Err(ArchiveError::Message(
            "文件夹不能直接打开，请进入文件夹选择文件".into(),
        ));
    }
    let relative = safe_relative(&entry.path)?;
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| ArchiveError::Message(format!("无法创建预览目录：{error}")))?
        .as_nanos();
    let preview_directory = std::env::temp_dir()
        .join("AZip")
        .join("Previews")
        .join(format!("{}-{unique}", std::process::id()));
    let summary = match extract_archive(
        path,
        preview_directory.clone(),
        false,
        Some(vec![entry.id.clone()]),
        password,
        ConflictPolicy::Overwrite,
        DirectoryPolicy::Prompt,
        Arc::new(AtomicBool::new(false)),
        ProgressChannel::new(|_| Ok(())),
    ) {
        Ok(summary) => summary,
        Err(error) => {
            let _ = fs::remove_dir_all(&preview_directory);
            return Err(error);
        }
    };
    let output = PathBuf::from(summary.destination).join(relative);
    if !output.is_file() {
        let _ = fs::remove_dir_all(&preview_directory);
        return Err(ArchiveError::Message(
            "文件预览失败，未生成可打开的文件".into(),
        ));
    }
    Ok((output, preview_directory))
}

fn extract_zip<R: Read + Seek>(
    reader: R,
    destination: &Path,
    selected: &Option<HashSet<String>>,
    password: Option<&str>,
    policy: ConflictPolicy,
    cancelled: &AtomicBool,
    reporter: &mut ProgressReporter,
    summary: &mut ExtractSummary,
) -> Result<(), ArchiveError> {
    let mut archive = ZipArchive::new(reader)?;
    for index in 0..archive.len() {
        check_cancelled(cancelled)?;
        let id = index.to_string();
        if selected.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        let metadata = archive.by_index_raw(index)?;
        let name = metadata.name()?.replace('\\', "/");
        if is_macos_metadata_path(&name) {
            continue;
        }
        let is_dir = metadata.is_dir();
        let is_symlink = metadata.is_symlink();
        let encrypted = metadata.encrypted();
        let size = metadata.size();
        drop(metadata);
        let relative = safe_relative(&name)?;
        if is_dir {
            create_secure_dir(destination, &relative)?;
            continue;
        }
        if is_symlink {
            summary.skipped_files += 1;
            reporter.skip_file(size);
            continue;
        }
        if encrypted && password.is_none() {
            return Err(ArchiveError::PasswordRequired);
        }
        reporter.start_file(&name);
        let mut input = if encrypted {
            archive
                .by_index_decrypt(index, password.unwrap_or("").as_bytes())
                .map_err(map_zip_password)?
        } else {
            archive.by_index(index)?
        };
        write_stream(
            &mut input,
            destination,
            &relative,
            size,
            policy,
            cancelled,
            reporter,
            summary,
        )?;
    }
    Ok(())
}

fn map_zip_password(error: zip::result::ZipError) -> ArchiveError {
    let detail = error.to_string().to_lowercase();
    if detail.contains("password") {
        ArchiveError::InvalidPassword
    } else {
        ArchiveError::Zip(error)
    }
}

fn extract_seven_z<R: Read + Seek>(
    reader: R,
    destination: &Path,
    selected: &Option<HashSet<String>>,
    password: Option<&str>,
    policy: ConflictPolicy,
    cancelled: &AtomicBool,
    reporter: &mut ProgressReporter,
    summary: &mut ExtractSummary,
) -> Result<(), ArchiveError> {
    let mut reader = seven_reader(reader, password)?;
    let mut ids_by_name: HashMap<String, VecDeque<usize>> = HashMap::new();
    for (index, entry) in reader.archive().files.iter().enumerate() {
        ids_by_name
            .entry(entry.name.clone())
            .or_default()
            .push_back(index);
    }
    let mut inner_error: Option<String> = None;
    let result = reader.for_each_entries(|entry, input| {
        let current = ids_by_name
            .get_mut(&entry.name)
            .and_then(VecDeque::pop_front)
            .unwrap_or(usize::MAX);
        let operation = (|| -> Result<bool, ArchiveError> {
            check_cancelled(cancelled)?;
            let id = current.to_string();
            if selected.as_ref().is_some_and(|ids| !ids.contains(&id)) {
                return Ok(true);
            }
            if is_macos_metadata_path(&entry.name) {
                return Ok(true);
            }
            let relative = safe_relative(&entry.name)?;
            if entry.is_directory {
                create_secure_dir(destination, &relative)?;
                return Ok(true);
            }
            reporter.start_file(&entry.name);
            write_stream(
                input,
                destination,
                &relative,
                entry.size,
                policy,
                cancelled,
                reporter,
                summary,
            )?;
            Ok(true)
        })();
        match operation {
            Ok(value) => Ok(value),
            Err(error) => {
                inner_error = Some(error.to_string());
                Err(sevenz_rust2::Error::from(io::Error::other(
                    error.to_string(),
                )))
            }
        }
    });
    check_cancelled(cancelled)?;
    if let Some(error) = inner_error {
        if error.starts_with("PASSWORD_REQUIRED") {
            return Err(ArchiveError::PasswordRequired);
        }
        if error.starts_with("INVALID_PASSWORD") {
            return Err(ArchiveError::InvalidPassword);
        }
        return Err(ArchiveError::Message(error));
    }
    result.map_err(|error| {
        if password.is_some() {
            ArchiveError::InvalidPassword
        } else {
            ArchiveError::Message(error.to_string())
        }
    })
}

struct RarProgressWriter<'a> {
    output: &'a mut dyn Write,
    cancelled: &'a AtomicBool,
    reporter: &'a mut ProgressReporter,
}

impl Write for RarProgressWriter<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "CANCELLED"));
        }
        let count = self.output.write(buffer)?;
        self.reporter.advance(count);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn extract_rar(
    path: &Path,
    destination: &Path,
    selected: &Option<HashSet<String>>,
    password: Option<&str>,
    policy: ConflictPolicy,
    cancelled: &AtomicBool,
    reporter: &mut ProgressReporter,
    summary: &mut ExtractSummary,
) -> Result<(), ArchiveError> {
    let mut archive = rar_reader(path, password)?;
    let headers_encrypted = archive.metadata().is_encrypted;
    let entries: Vec<_> = archive.entries().collect();
    for (index, info) in entries.into_iter().enumerate() {
        check_cancelled(cancelled)?;
        let id = index.to_string();
        if selected.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        let name = info.raw_name.replace('\\', "/");
        if is_macos_metadata_path(&name) {
            continue;
        }
        let relative = safe_relative(&name)?;
        if info.is_directory {
            create_secure_dir(destination, &relative)?;
            continue;
        }
        let size = info.unpacked_size.unwrap_or(0);
        if info.is_symlink || info.is_hardlink || info.is_file_copy {
            summary.skipped_files += 1;
            reporter.skip_file(size);
            continue;
        }
        let encrypted = headers_encrypted || info.is_encrypted;
        if encrypted && password.is_none() {
            return Err(ArchiveError::PasswordRequired);
        }
        reporter.start_file(&name);
        let input = archive
            .by_index(index)
            .map_err(|error| map_rar_error(error, encrypted, password.is_some()))?;
        write_output(
            destination,
            &relative,
            size,
            policy,
            cancelled,
            reporter,
            summary,
            move |writer, cancelled, reporter| {
                let mut output = RarProgressWriter {
                    output: writer,
                    cancelled,
                    reporter,
                };
                input.copy_to(&mut output).map_err(|error| {
                    if cancelled.load(Ordering::Relaxed) {
                        ArchiveError::Cancelled
                    } else {
                        map_rar_error(error, encrypted, password.is_some())
                    }
                })?;
                Ok(())
            },
        )?;
    }
    Ok(())
}

fn extract_tar(
    path: &Path,
    format: Format,
    destination: &Path,
    selected: &Option<HashSet<String>>,
    policy: ConflictPolicy,
    cancelled: &AtomicBool,
    reporter: &mut ProgressReporter,
    summary: &mut ExtractSummary,
) -> Result<(), ArchiveError> {
    let mut archive = tar::Archive::new(compressed_reader(path, format)?);
    for (index, item) in archive.entries()?.enumerate() {
        check_cancelled(cancelled)?;
        let mut entry = item?;
        let id = index.to_string();
        if selected.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        let name = entry.path()?.to_string_lossy().replace('\\', "/");
        if is_macos_metadata_path(&name) {
            continue;
        }
        let relative = safe_relative(&name)?;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            create_secure_dir(destination, &relative)?;
            continue;
        }
        if kind.is_symlink() || kind.is_hard_link() || !kind.is_file() {
            summary.skipped_files += 1;
            reporter.skip_file(entry.size());
            continue;
        }
        let size = entry.size();
        reporter.start_file(&name);
        write_stream(
            &mut entry,
            destination,
            &relative,
            size,
            policy,
            cancelled,
            reporter,
            summary,
        )?;
    }
    Ok(())
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), ArchiveError> {
    if cancelled.load(Ordering::Relaxed) {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}

fn safe_relative(name: &str) -> Result<PathBuf, ArchiveError> {
    let normalized = name.replace('\\', "/");
    let path = Path::new(&normalized);
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(value) if !value.is_empty() => result.push(value),
            Component::CurDir => {}
            _ => return Err(ArchiveError::UnsafePath(name.into())),
        }
    }
    if result.as_os_str().is_empty() {
        return Err(ArchiveError::UnsafePath(name.into()));
    }
    Ok(result)
}

fn ensure_safe_components(destination: &Path, relative: &Path) -> Result<(), ArchiveError> {
    let mut current = destination.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ArchiveError::UnsafePath(
                    current.to_string_lossy().into_owned(),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn create_secure_dir(destination: &Path, relative: &Path) -> Result<PathBuf, ArchiveError> {
    ensure_safe_components(destination, relative)?;
    let output = destination.join(relative);
    fs::create_dir_all(&output)?;
    Ok(output)
}

fn available_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|value| format!(".{}", value.to_string_lossy()))
        .unwrap_or_default();
    for index in 2..100_000 {
        let candidate = parent.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    path
}

fn write_stream(
    input: &mut dyn Read,
    destination: &Path,
    relative: &Path,
    size: u64,
    policy: ConflictPolicy,
    cancelled: &AtomicBool,
    reporter: &mut ProgressReporter,
    summary: &mut ExtractSummary,
) -> Result<(), ArchiveError> {
    write_output(
        destination,
        relative,
        size,
        policy,
        cancelled,
        reporter,
        summary,
        |writer, cancelled, reporter| {
            let mut buffer = vec![0_u8; COPY_BUFFER_SIZE];
            loop {
                check_cancelled(cancelled)?;
                let count = input.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                writer.write_all(&buffer[..count])?;
                reporter.advance(count);
            }
            Ok(())
        },
    )
}

fn write_output<F>(
    destination: &Path,
    relative: &Path,
    size: u64,
    policy: ConflictPolicy,
    cancelled: &AtomicBool,
    reporter: &mut ProgressReporter,
    summary: &mut ExtractSummary,
    write_operation: F,
) -> Result<(), ArchiveError>
where
    F: FnOnce(&mut dyn Write, &AtomicBool, &mut ProgressReporter) -> Result<(), ArchiveError>,
{
    ensure_safe_components(destination, relative)?;
    let original = destination.join(relative);
    if original.exists() && matches!(policy, ConflictPolicy::Skip) {
        summary.skipped_files += 1;
        reporter.skip_file(size);
        return Ok(());
    }
    let output = if matches!(policy, ConflictPolicy::Rename) {
        available_path(original)
    } else {
        original
    };
    if let Some(parent) = output.parent() {
        let parent_relative = parent
            .strip_prefix(destination)
            .map_err(|_| ArchiveError::UnsafePath(relative.to_string_lossy().into_owned()))?;
        create_secure_dir(destination, parent_relative)?;
    }
    if output.is_dir() {
        return Err(ArchiveError::Message(format!(
            "目标位置已有同名文件夹：{}",
            output.to_string_lossy()
        )));
    }
    let file_name = output.file_name().unwrap_or_default().to_string_lossy();
    let temporary = output
        .parent()
        .unwrap_or(destination)
        .join(format!(".{file_name}.azip-{}-part", std::process::id()));
    let operation = (|| -> Result<(), ArchiveError> {
        let mut writer = File::create(&temporary).map_err(|error| {
            ArchiveError::Message(format!(
                "无法写入目标文件“{}”：{error}",
                output.to_string_lossy()
            ))
        })?;
        write_operation(&mut writer, cancelled, reporter)?;
        writer.flush()?;
        drop(writer);
        if output.exists() && matches!(policy, ConflictPolicy::Overwrite) {
            fs::remove_file(&output)?;
        }
        fs::rename(&temporary, &output)?;
        summary.extracted_files += 1;
        reporter.finish_file();
        Ok(())
    })();
    if operation.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    operation
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("azip-{name}-{}-{unique}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn join(&self, path: impl AsRef<Path>) -> PathBuf {
            self.0.join(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn channel() -> ProgressChannel<ExtractProgress> {
        ProgressChannel::new(|_| Ok(()))
    }

    fn create_zip(path: &Path) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("docs/hello.txt", options).unwrap();
        writer.write_all(b"hello from AZip").unwrap();
        writer.start_file("root.txt", options).unwrap();
        writer.write_all(b"root file").unwrap();
        writer.finish().unwrap();
    }

    #[test]
    fn reads_and_seeks_across_split_volume_boundaries() {
        let root = TestDir::new("split-reader");
        let first = root.join("sample.zip.001");
        fs::write(&first, b"abc").unwrap();
        fs::write(root.join("sample.zip.002"), b"def").unwrap();
        fs::write(root.join("sample.zip.003"), b"ghij").unwrap();
        let mut reader = SplitReader::open(&first).unwrap();
        assert_eq!(reader.total_size, 10);
        assert_eq!(reader.volume_count(), 3);
        reader.seek(SeekFrom::Start(2)).unwrap();
        let mut output = [0_u8; 6];
        reader.read_exact(&mut output).unwrap();
        assert_eq!(&output, b"cdefgh");
        reader.seek(SeekFrom::End(-2)).unwrap();
        let mut ending = [0_u8; 2];
        reader.read_exact(&mut ending).unwrap();
        assert_eq!(&ending, b"ij");
        reader.seek(SeekFrom::Current(-4)).unwrap();
        let mut cross_boundary = [0_u8; 4];
        reader.read_exact(&mut cross_boundary).unwrap();
        assert_eq!(&cross_boundary, b"ghij");
        assert!(reader.seek(SeekFrom::Current(-100)).is_err());
    }

    #[test]
    fn rejects_missing_later_and_arbitrary_numeric_volumes() {
        let root = TestDir::new("split-validation");
        let first = root.join("sample.zip.001");
        fs::write(&first, b"first").unwrap();
        fs::write(root.join("sample.zip.002"), b"second").unwrap();
        fs::write(root.join("sample.zip.003"), b"third").unwrap();
        fs::remove_file(root.join("sample.zip.002")).unwrap();
        let missing = SplitReader::open(&first).err().unwrap().to_string();
        assert!(missing.contains("sample.zip.002"));

        let later = open_archive(root.join("sample.zip.003"), None)
            .unwrap_err()
            .to_string();
        assert!(later.contains("第一卷"));
        let arbitrary = root.join("other.001");
        create_zip(&arbitrary);
        assert!(open_archive(arbitrary, None).is_err());
    }

    #[test]
    fn rejects_split_suffix_that_disagrees_with_file_header() {
        let root = TestDir::new("split-format-mismatch");
        let path = root.join("mismatch.zip.001");
        fs::write(&path, [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c, 0, 0]).unwrap();
        let error = open_archive(path, None).unwrap_err().to_string();
        assert!(error.contains("真实格式不一致"));
    }

    #[test]
    fn directly_reads_and_smart_extracts_split_zip_without_combining() {
        let root = TestDir::new("split-smart-extract");
        let ordinary = root.join("test00001.zip");
        create_zip(&ordinary);
        let bytes = fs::read(&ordinary).unwrap();
        fs::remove_file(&ordinary).unwrap();
        for (index, chunk) in bytes.chunks(17).enumerate() {
            fs::write(root.join(format!("test00001.zip.{:03}", index + 1)), chunk).unwrap();
        }
        let first = root.join("test00001.zip.001");
        let info = open_archive(first.clone(), None).unwrap();
        assert!(info.is_split);
        assert_eq!(info.volume_count, bytes.len().div_ceil(17));
        assert_eq!(info.compressed_size, bytes.len() as u64);
        assert_eq!(archive_folder_name(&first), "test00001");
        let output = root.join("output");
        let summary = extract_archive(
            first,
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(summary.extracted_files, 2);
        assert_eq!(
            fs::read_to_string(output.join("test00001/docs/hello.txt")).unwrap(),
            "hello from AZip"
        );
        assert_eq!(
            fs::read_to_string(output.join("test00001/root.txt")).unwrap(),
            "root file"
        );
        assert!(!root.join("test00001.zip").exists());
    }

    #[test]
    fn resolves_desktop_and_archive_relative_destinations() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(
            resolve_destination("~/Desktop", Path::new("/tmp/sample.zip")).unwrap(),
            home.join("Desktop"),
        );
        assert_eq!(
            resolve_destination("Desktop", Path::new("/tmp/sample.zip")).unwrap(),
            home.join("Desktop"),
        );
        assert_eq!(
            resolve_destination("output", Path::new("/tmp/sample.zip")).unwrap(),
            PathBuf::from("/tmp/output"),
        );
    }

    #[test]
    fn identifies_only_macos_metadata_directories() {
        assert!(is_macos_metadata_path("__MACOSX/"));
        assert!(is_macos_metadata_path("__MACOSX/docs/._hello.txt"));
        assert!(is_macos_metadata_path("docs/__MACOSX/._hello.txt"));
        assert!(is_macos_metadata_path("__MACOSX\\docs\\._hello.txt"));
        assert!(!is_macos_metadata_path("docs/__MACOSX_notes/hello.txt"));
        assert!(!is_macos_metadata_path("docs/hello.txt"));
    }

    #[test]
    fn removes_macos_metadata_from_zip_without_changing_smart_destination() {
        let root = TestDir::new("macos-metadata-zip");
        let archive_path = root.join("sample.zip");
        let mut writer = zip::ZipWriter::new(File::create(&archive_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer.add_directory("__MACOSX/", options).unwrap();
        writer
            .start_file("__MACOSX/docs/._hello.txt", options)
            .unwrap();
        writer.write_all(b"resource fork").unwrap();
        writer.start_file("docs/hello.txt", options).unwrap();
        writer.write_all(b"normal file").unwrap();
        writer
            .start_file("docs/__MACOSX/._nested.txt", options)
            .unwrap();
        writer.write_all(b"nested resource fork").unwrap();
        writer
            .start_file("docs/__MACOSX_notes/keep.txt", options)
            .unwrap();
        writer.write_all(b"keep").unwrap();
        writer.finish().unwrap();

        let info = open_archive(archive_path.clone(), None).unwrap();
        assert_eq!(info.entries.len(), 2);
        assert!(info
            .entries
            .iter()
            .all(|entry| !is_macos_metadata_path(&entry.path)));
        let output = root.join("output");
        let summary = extract_archive(
            archive_path,
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(summary.extracted_files, 2);
        assert_eq!(
            PathBuf::from(&summary.destination),
            fs::canonicalize(&output).unwrap()
        );
        assert_eq!(
            fs::read_to_string(output.join("docs/hello.txt")).unwrap(),
            "normal file"
        );
        assert_eq!(
            fs::read_to_string(output.join("docs/__MACOSX_notes/keep.txt")).unwrap(),
            "keep"
        );
        assert!(!output.join("__MACOSX").exists());
        assert!(!output.join("docs/__MACOSX").exists());
        assert!(!output.join("sample").exists());
    }

    #[test]
    fn rejects_unsafe_paths() {
        assert!(safe_relative("../escape.txt").is_err());
        assert!(safe_relative("/absolute.txt").is_err());
        assert!(safe_relative("folder/../../escape.txt").is_err());
        assert_eq!(
            safe_relative("folder/file.txt").unwrap(),
            PathBuf::from("folder/file.txt")
        );
        assert_eq!(
            safe_relative("folder\\file.txt").unwrap(),
            PathBuf::from("folder/file.txt")
        );
    }

    #[test]
    fn chooses_non_conflicting_name() {
        let root = TestDir::new("rename");
        let original = root.join("report.txt");
        File::create(&original).unwrap();
        assert_eq!(available_path(original), root.join("report (2).txt"));
    }

    #[test]
    fn extracts_selected_zip_entry_and_renames_on_conflict() {
        let root = TestDir::new("zip-select");
        let archive_path = root.join("sample.zip");
        create_zip(&archive_path);
        let info = open_archive(archive_path.clone(), None).unwrap();
        assert_eq!(info.entries.len(), 2);
        assert!(!info.used_password);
        assert!(info.entries.iter().all(|entry| !entry.encrypted));
        let selected = info
            .entries
            .iter()
            .find(|entry| entry.path == "docs/hello.txt")
            .unwrap();
        let output = root.join("output");
        let summary = extract_archive(
            archive_path.clone(),
            output.clone(),
            false,
            Some(vec![selected.id.clone()]),
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(summary.extracted_files, 1);
        assert_eq!(
            fs::read_to_string(output.join("docs/hello.txt")).unwrap(),
            "hello from AZip"
        );
        assert!(!output.join("root.txt").exists());
        extract_archive(
            archive_path,
            output.clone(),
            false,
            Some(vec![selected.id.clone()]),
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("docs/hello (2).txt")).unwrap(),
            "hello from AZip"
        );
        assert_eq!(
            fs::read_to_string(output.join("docs/hello.txt")).unwrap(),
            "hello from AZip"
        );
    }

    #[test]
    fn smart_extract_creates_archive_folder_for_multiple_roots() {
        let root = TestDir::new("smart-multiple-roots");
        let archive_path = root.join("sample.zip");
        create_zip(&archive_path);
        let output = root.join("output");
        let summary = extract_archive(
            archive_path,
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(summary.extracted_files, 2);
        assert_eq!(
            fs::read_to_string(output.join("sample/docs/hello.txt")).unwrap(),
            "hello from AZip"
        );
        assert_eq!(
            fs::read_to_string(output.join("sample/root.txt")).unwrap(),
            "root file"
        );
        assert!(!output.join("root.txt").exists());
    }

    #[test]
    fn previews_only_the_selected_file() {
        let root = TestDir::new("single-file-preview");
        let archive_path = root.join("sample.zip");
        create_zip(&archive_path);
        let info = open_archive(archive_path.clone(), None).unwrap();
        let selected = info
            .entries
            .iter()
            .find(|entry| entry.path == "docs/hello.txt")
            .unwrap();
        let (preview, preview_directory) =
            preview_archive_entry(archive_path, &selected.id, None).unwrap();
        assert_eq!(fs::read_to_string(&preview).unwrap(), "hello from AZip");
        assert_eq!(
            preview,
            fs::canonicalize(&preview_directory)
                .unwrap()
                .join("docs/hello.txt")
        );
        assert!(!preview_directory.join("root.txt").exists());
        fs::remove_dir_all(preview_directory).unwrap();
    }

    #[test]
    fn prompts_overwrites_and_copies_existing_smart_destination() {
        let root = TestDir::new("directory-conflict");
        let archive_path = root.join("sample.zip");
        create_zip(&archive_path);
        let output = root.join("output");
        let existing = output.join("sample");
        fs::create_dir_all(&existing).unwrap();
        fs::write(existing.join("root.txt"), "original").unwrap();
        fs::write(existing.join("keep.txt"), "keep").unwrap();

        let error = extract_archive(
            archive_path.clone(),
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap_err();
        assert!(matches!(error, ArchiveError::DestinationExists(_)));
        assert_eq!(
            fs::read_to_string(existing.join("root.txt")).unwrap(),
            "original"
        );
        assert!(!existing.join("docs/hello.txt").exists());

        let copy = extract_archive(
            archive_path.clone(),
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Copy,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            PathBuf::from(&copy.destination),
            fs::canonicalize(output.join("sample (2)")).unwrap()
        );
        assert_eq!(
            fs::read_to_string(output.join("sample (2)/root.txt")).unwrap(),
            "root file"
        );
        assert_eq!(
            fs::read_to_string(existing.join("root.txt")).unwrap(),
            "original"
        );

        extract_archive(
            archive_path,
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Overwrite,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(existing.join("root.txt")).unwrap(),
            "root file"
        );
        assert_eq!(
            fs::read_to_string(existing.join("docs/hello.txt")).unwrap(),
            "hello from AZip"
        );
        assert_eq!(
            fs::read_to_string(existing.join("keep.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn reads_and_extracts_password_zip() {
        if !std::process::Command::new("zip").arg("-h").status().is_ok() {
            return;
        }
        let root = TestDir::new("zip-password");
        fs::write(root.join("secret.txt"), "classified").unwrap();
        let status = std::process::Command::new("zip")
            .current_dir(&root.0)
            .args(["-q", "-P", "secret", "protected.zip", "secret.txt"])
            .status()
            .unwrap();
        assert!(status.success());
        let archive_path = root.join("protected.zip");
        let info = open_archive(archive_path.clone(), None).unwrap();
        assert!(info.entries[0].encrypted);
        let output = root.join("output");
        let wrong = extract_archive(
            archive_path.clone(),
            root.join("wrong"),
            false,
            None,
            Some("wrong"),
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        );
        assert!(wrong.is_err());
        extract_archive(
            archive_path.clone(),
            output.clone(),
            false,
            None,
            Some("secret"),
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("secret.txt")).unwrap(),
            "classified"
        );
        let (preview, preview_directory) =
            preview_archive_entry(archive_path, &info.entries[0].id, Some("secret")).unwrap();
        assert_eq!(fs::read_to_string(preview).unwrap(), "classified");
        fs::remove_dir_all(preview_directory).unwrap();
    }

    #[test]
    fn reads_and_extracts_encrypted_seven_z() {
        let root = TestDir::new("seven-z");
        fs::write(root.join("secret.txt"), "seven z secret").unwrap();
        let archive_path = root.join("protected.7z");
        sevenz_rust2::compress_to_path_encrypted(
            root.join("secret.txt"),
            &archive_path,
            Password::from("secret"),
        )
        .unwrap();
        assert!(open_archive(archive_path.clone(), None).is_err());
        let info = open_archive(archive_path.clone(), Some("secret")).unwrap();
        assert!(info.entries.iter().any(|entry| entry.encrypted));
        let output = root.join("output");
        extract_archive(
            archive_path,
            output.clone(),
            false,
            None,
            Some("secret"),
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("secret.txt")).unwrap(),
            "seven z secret"
        );
    }

    #[test]
    fn removes_macos_metadata_from_seven_z() {
        let root = TestDir::new("macos-metadata-seven-z");
        let source = root.join("source");
        fs::create_dir_all(source.join("docs")).unwrap();
        fs::create_dir_all(source.join("__MACOSX/docs")).unwrap();
        fs::write(source.join("docs/hello.txt"), "normal seven z file").unwrap();
        fs::write(source.join("__MACOSX/docs/._hello.txt"), "resource fork").unwrap();
        let archive_path = root.join("sample.7z");
        sevenz_rust2::compress_to_path(&source, &archive_path).unwrap();

        let info = open_archive(archive_path.clone(), None).unwrap();
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path.ends_with("docs/hello.txt")));
        assert!(info
            .entries
            .iter()
            .all(|entry| !is_macos_metadata_path(&entry.path)));
        let output = root.join("output");
        extract_archive(
            archive_path,
            output.clone(),
            false,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("docs/hello.txt")).unwrap(),
            "normal seven z file"
        );
        assert!(!output.join("__MACOSX").exists());
    }

    #[test]
    fn extracts_selected_tar_entry() {
        let root = TestDir::new("tar");
        let archive_path = root.join("sample.tar");
        let mut writer = tar::Builder::new(File::create(&archive_path).unwrap());
        let mut header = tar::Header::new_gnu();
        header.set_path("folder/item.txt").unwrap();
        header.set_size(7);
        header.set_mode(0o644);
        header.set_cksum();
        writer.append(&header, &b"tarball"[..]).unwrap();
        header.set_path("__MACOSX/folder/._item.txt").unwrap();
        header.set_size(4);
        header.set_cksum();
        writer.append(&header, &b"junk"[..]).unwrap();
        writer.finish().unwrap();
        let info = open_archive(archive_path.clone(), None).unwrap();
        let output = root.join("output");
        extract_archive(
            archive_path,
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(info.entries.len(), 1);
        assert_eq!(
            fs::read_to_string(output.join("folder/item.txt")).unwrap(),
            "tarball"
        );
        assert!(!output.join("__MACOSX").exists());
    }

    // RAR3/RAR5 public fixtures: ssokolow/rar-test-files, CC0-1.0.
    // See tests/fixtures/rar/LICENSE.cc0. Encrypted and metadata fixtures were
    // generated from AZip-owned text inputs with the official RARLAB 7.23 tool.
    fn rar_fixture(name: &str) -> PathBuf {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let fixtures = manifest.join("tests/fixtures/rar");
        let fixtures = if fixtures.is_dir() {
            fixtures
        } else {
            manifest.join("../src-tauri/tests/fixtures/rar")
        };
        fixtures.join(name)
    }

    #[test]
    fn reads_and_extracts_real_rar4_and_rar5() {
        let root = TestDir::new("rar-basic");
        for (fixture, output_name) in [("testfile.rar3.rar", "rar4"), ("testfile.rar5.rar", "rar5")]
        {
            let archive_path = rar_fixture(fixture);
            assert_eq!(detect_format(&archive_path).unwrap().label(), "RAR");
            let info = open_archive(archive_path.clone(), None).unwrap();
            assert_eq!(info.format, "RAR");
            assert_eq!(info.entries.len(), 1);
            assert_eq!(info.entries[0].path, "testfile.txt");
            assert!(!info.entries[0].encrypted);
            let output = root.join(output_name);
            let summary = extract_archive(
                archive_path,
                output.clone(),
                false,
                None,
                None,
                ConflictPolicy::Rename,
                DirectoryPolicy::Prompt,
                Arc::new(AtomicBool::new(false)),
                channel(),
            )
            .unwrap();
            assert_eq!(summary.extracted_files, 1);
            assert_eq!(summary.processed_bytes, info.total_size);
            assert_eq!(
                fs::read_to_string(output.join("testfile.txt")).unwrap(),
                "Testing 123\n"
            );
        }
    }

    #[test]
    fn smart_extracts_rar_and_selects_solid_entries() {
        let root = TestDir::new("rar-selection");
        for fixture in ["testfile.rar3.cbr", "testfile.rar5.cbr"] {
            let archive_path = rar_fixture(fixture);
            let info = open_archive(archive_path.clone(), None).unwrap();
            assert_eq!(info.entries.len(), 2);
            let output = root.join(format!("{fixture}-output"));
            let summary = extract_archive(
                archive_path,
                output.clone(),
                true,
                None,
                None,
                ConflictPolicy::Rename,
                DirectoryPolicy::Prompt,
                Arc::new(AtomicBool::new(false)),
                channel(),
            )
            .unwrap();
            assert_eq!(summary.extracted_files, 2);
            let destination = PathBuf::from(summary.destination);
            assert_eq!(
                fs::metadata(destination.join("testfile.png"))
                    .unwrap()
                    .len(),
                87
            );
            assert_eq!(
                fs::metadata(destination.join("testfile.jpg"))
                    .unwrap()
                    .len(),
                220
            );
        }

        for fixture in ["testfile.rar3.solid.cbr", "testfile.rar5.solid.cbr"] {
            let archive_path = rar_fixture(fixture);
            let info = open_archive(archive_path.clone(), None).unwrap();
            let selected = info
                .entries
                .iter()
                .find(|entry| entry.path == "testfile.png")
                .unwrap();
            let output = root.join(format!("{fixture}-selected"));
            let summary = extract_archive(
                archive_path,
                output.clone(),
                false,
                Some(vec![selected.id.clone()]),
                None,
                ConflictPolicy::Rename,
                DirectoryPolicy::Prompt,
                Arc::new(AtomicBool::new(false)),
                channel(),
            )
            .unwrap();
            assert_eq!(summary.extracted_files, 1);
            assert!(output.join("testfile.png").is_file());
            assert!(!output.join("testfile.jpg").exists());
        }
    }

    #[test]
    fn previews_rar_entry_with_system_preview_pipeline() {
        let archive_path = rar_fixture("testfile.rar3.cbr");
        let info = open_archive(archive_path.clone(), None).unwrap();
        let selected = info
            .entries
            .iter()
            .find(|entry| entry.path == "testfile.jpg")
            .unwrap();
        let (preview, preview_directory) =
            preview_archive_entry(archive_path, &selected.id, None).unwrap();
        assert_eq!(fs::metadata(preview).unwrap().len(), 220);
        assert!(!preview_directory.join("testfile.png").exists());
        fs::remove_dir_all(preview_directory).unwrap();
    }

    #[test]
    fn handles_rar_file_and_header_passwords() {
        let root = TestDir::new("rar-passwords");
        let protected = rar_fixture("protected.rar");
        let info = open_archive(protected.clone(), None).unwrap();
        assert!(info.entries[0].encrypted);
        let missing = extract_archive(
            protected.clone(),
            root.join("missing"),
            false,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap_err();
        assert!(matches!(missing, ArchiveError::PasswordRequired));
        let wrong = extract_archive(
            protected.clone(),
            root.join("wrong"),
            false,
            None,
            Some("wrong"),
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap_err();
        assert!(matches!(wrong, ArchiveError::InvalidPassword));
        let output = root.join("protected-output");
        extract_archive(
            protected,
            output.clone(),
            false,
            None,
            Some("AZip-secret"),
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("secret.txt")).unwrap(),
            "AZip encrypted RAR content\n"
        );

        let headers = rar_fixture("headers.rar");
        assert!(matches!(
            open_archive(headers.clone(), None),
            Err(ArchiveError::PasswordRequired)
        ));
        assert!(matches!(
            open_archive(headers.clone(), Some("wrong")),
            Err(ArchiveError::InvalidPassword)
        ));
        let info = open_archive(headers.clone(), Some("AZip-secret")).unwrap();
        assert!(info.entries.iter().all(|entry| entry.encrypted));
        let output = root.join("headers-output");
        extract_archive(
            headers,
            output.clone(),
            false,
            None,
            Some("AZip-secret"),
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("secret.txt")).unwrap(),
            "AZip encrypted RAR content\n"
        );
    }

    #[test]
    fn removes_macos_metadata_and_copies_conflicting_rar_destination() {
        let root = TestDir::new("rar-metadata");
        let archive_path = rar_fixture("metadata.rar");
        let info = open_archive(archive_path.clone(), None).unwrap();
        assert_eq!(info.entries.len(), 3);
        assert!(info
            .entries
            .iter()
            .all(|entry| !is_macos_metadata_path(&entry.path)));
        let output = root.join("output");
        let first = extract_archive(
            archive_path.clone(),
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Prompt,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(first.extracted_files, 2);
        assert_eq!(
            fs::read_to_string(output.join("metadata/docs/hello.txt")).unwrap(),
            "RAR normal file\n"
        );
        assert_eq!(
            fs::read_to_string(output.join("metadata/root.txt")).unwrap(),
            "RAR root file\n"
        );
        assert!(!output.join("metadata/__MACOSX").exists());
        let second = extract_archive(
            archive_path,
            output.clone(),
            true,
            None,
            None,
            ConflictPolicy::Rename,
            DirectoryPolicy::Copy,
            Arc::new(AtomicBool::new(false)),
            channel(),
        )
        .unwrap();
        assert_eq!(
            PathBuf::from(second.destination),
            fs::canonicalize(output.join("metadata (2)")).unwrap()
        );
        assert!(output.join("metadata (2)/docs/hello.txt").is_file());
    }
}
