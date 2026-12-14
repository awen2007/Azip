use flate2::{write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use sevenz_rust2::{encoder_options::AesEncoderOptions, ArchiveWriter, EncoderMethod, Password};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use crate::progress::ProgressChannel;
use zip::{write::SimpleFileOptions, ZipWriter};

const COPY_BUFFER_SIZE: usize = 128 * 1024;
const MIN_VOLUME_SIZE: u64 = 64 * 1024;
const MAX_VOLUME_SIZE: u64 = 1024 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum CompressionFormat {
    #[serde(rename = "zip")]
    Zip,
    #[serde(rename = "7z")]
    SevenZ,
    #[serde(rename = "tar.gz")]
    TarGz,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressProgress {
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
pub struct CompressSummary {
    /// 普通压缩为压缩包路径；分卷压缩为第一卷路径。
    pub path: String,
    pub compressed_files: usize,
    pub source_bytes: u64,
    pub compressed_bytes: u64,
    pub volume_count: usize,
    pub is_split: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum CompressError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("7Z 压缩失败：{0}")]
    SevenZ(#[from] sevenz_rust2::Error),
    #[error("{0}")]
    Message(String),
}

#[derive(Debug)]
struct SourceEntry {
    source: PathBuf,
    archive_name: String,
    is_dir: bool,
    size: u64,
}

struct Progress {
    channel: ProgressChannel<CompressProgress>,
    current_file: String,
    processed_bytes: u64,
    total_bytes: u64,
    completed_files: usize,
    total_files: usize,
}

impl Progress {
    fn new(channel: ProgressChannel<CompressProgress>, total_bytes: u64, total_files: usize) -> Self {
        let mut progress = Self {
            channel,
            current_file: String::new(),
            processed_bytes: 0,
            total_bytes,
            completed_files: 0,
            total_files,
        };
        progress.emit("preparing");
        progress
    }

    fn start(&mut self, name: &str) {
        self.current_file = name.into();
        self.emit("compressing");
    }

    fn advance(&mut self, count: usize) {
        self.processed_bytes = self.processed_bytes.saturating_add(count as u64);
        self.emit("compressing");
    }

    fn finish_file(&mut self, size: u64, already_counted: bool) {
        if !already_counted {
            self.processed_bytes = self.processed_bytes.saturating_add(size);
        }
        self.completed_files += 1;
        self.emit("compressing");
    }

    fn emit(&mut self, stage: &str) {
        let percent = if self.total_bytes == 0 {
            if self.total_files == 0 {
                100.0
            } else {
                self.completed_files as f64 * 100.0 / self.total_files as f64
            }
        } else {
            (self.processed_bytes as f64 * 100.0 / self.total_bytes as f64).min(100.0)
        };
        let _ = self.channel.send(CompressProgress {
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

struct ProgressReader<'a> {
    input: File,
    progress: &'a mut Progress,
}

impl Read for ProgressReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        if count > 0 {
            self.progress.advance(count);
        }
        Ok(count)
    }
}

fn collect_source(
    path: &Path,
    archive_name: String,
    entries: &mut Vec<SourceEntry>,
) -> Result<(), CompressError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        CompressError::Message(format!("无法读取“{}”：{error}", path.to_string_lossy()))
    })?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    let is_dir = metadata.is_dir();
    if !is_dir && !metadata.is_file() {
        return Ok(());
    }
    entries.push(SourceEntry {
        source: path.to_path_buf(),
        archive_name: archive_name.clone(),
        is_dir,
        size: if is_dir { 0 } else { metadata.len() },
    });
    if is_dir {
        let mut children = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
        children.sort_by_key(|entry| entry.file_name());
        for child in children {
            let name = child.file_name().to_string_lossy().into_owned();
            collect_source(&child.path(), format!("{archive_name}/{name}"), entries)?;
        }
    }
    Ok(())
}

fn collect_entries(paths: &[PathBuf]) -> Result<Vec<SourceEntry>, CompressError> {
    if paths.is_empty() {
        return Err(CompressError::Message("请选择要压缩的文件或文件夹".into()));
    }
    let mut names = HashSet::new();
    let mut entries = Vec::new();
    for path in paths {
        if !path.is_absolute() {
            return Err(CompressError::Message(format!(
                "请使用完整文件路径：{}",
                path.to_string_lossy()
            )));
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if name.is_empty() {
            return Err(CompressError::Message(format!(
                "无法压缩该位置：{}",
                path.to_string_lossy()
            )));
        }
        if !names.insert(name.clone()) {
            return Err(CompressError::Message(format!(
                "所选内容包含同名项目“{name}”，请分别压缩"
            )));
        }
        collect_source(path, name, &mut entries)?;
    }
    if entries.is_empty() {
        return Err(CompressError::Message(
            "所选位置没有可压缩的普通文件或文件夹".into(),
        ));
    }
    Ok(entries)
}

fn numbered_output(path: &Path, index: usize) -> PathBuf {
    if index == 1 {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, extension) = if file_name.to_lowercase().ends_with(".tar.gz") {
        (
            file_name[..file_name.len() - 7].to_string(),
            file_name[file_name.len() - 7..].to_string(),
        )
    } else {
        (
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path.extension()
                .map(|value| format!(".{}", value.to_string_lossy()))
                .unwrap_or_default(),
        )
    };
    parent.join(format!("{stem} ({index}){extension}"))
}

fn available_output(path: PathBuf) -> PathBuf {
    for index in 1..100_000 {
        let candidate = numbered_output(&path, index);
        if !candidate.exists() {
            return candidate;
        }
    }
    path
}

fn volume_path(destination: &Path, index: usize) -> PathBuf {
    let parent = destination.parent().unwrap_or_else(|| Path::new(""));
    let file_name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    parent.join(format!("{file_name}.{index:03}"))
}

fn available_volume_output(path: PathBuf, volume_count: usize) -> PathBuf {
    for index in 1..100_000 {
        let candidate = numbered_output(&path, index);
        if candidate.exists() {
            continue;
        }
        if (1..=volume_count).all(|volume| !volume_path(&candidate, volume).exists()) {
            return candidate;
        }
    }
    path
}

fn compress_zip(
    entries: &[SourceEntry],
    temporary: &Path,
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<(), CompressError> {
    let mut writer = ZipWriter::new(File::create(temporary)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let options = match password {
        Some(value) if !value.is_empty() => {
            options.with_aes_encryption(zip::AesMode::Aes256, value)
        }
        _ => options,
    };
    for entry in entries {
        progress.start(&entry.archive_name);
        if entry.is_dir {
            writer.add_directory(
                format!("{}/", entry.archive_name.trim_end_matches('/')),
                options,
            )?;
            continue;
        }
        writer.start_file(&entry.archive_name, options)?;
        let mut input = File::open(&entry.source)?;
        let mut buffer = vec![0_u8; COPY_BUFFER_SIZE];
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            writer.write_all(&buffer[..count])?;
            progress.advance(count);
        }
        progress.finish_file(entry.size, true);
    }
    writer.finish()?;
    Ok(())
}

fn compress_seven_z(
    entries: &[SourceEntry],
    temporary: &Path,
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<(), CompressError> {
    let mut writer = ArchiveWriter::create(temporary)?;
    if let Some(value) = password.filter(|value| !value.is_empty()) {
        writer.set_content_methods(vec![
            AesEncoderOptions::new(Password::from(value)).into(),
            EncoderMethod::LZMA2.into(),
        ]);
    }
    for entry in entries {
        progress.start(&entry.archive_name);
        let archive_entry =
            sevenz_rust2::ArchiveEntry::from_path(&entry.source, entry.archive_name.clone());
        if entry.is_dir {
            writer.push_archive_entry::<&[u8]>(archive_entry, None)?;
        } else {
            writer.push_archive_entry(archive_entry, Some(File::open(&entry.source)?))?;
            progress.finish_file(entry.size, false);
        }
    }
    writer.finish()?;
    Ok(())
}

fn compress_tar_gz(
    entries: &[SourceEntry],
    temporary: &Path,
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<(), CompressError> {
    if password.filter(|value| !value.is_empty()).is_some() {
        return Err(CompressError::Message("TAR.GZ 格式不支持密码加密".into()));
    }
    let encoder = GzEncoder::new(File::create(temporary)?, Compression::default());
    let mut writer = tar::Builder::new(encoder);
    for entry in entries {
        progress.start(&entry.archive_name);
        if entry.is_dir {
            writer.append_dir(entry.archive_name.trim_end_matches('/'), &entry.source)?;
            continue;
        }
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&fs::metadata(&entry.source)?);
        header.set_size(entry.size);
        header.set_cksum();
        let mut reader = ProgressReader {
            input: File::open(&entry.source)?,
            progress,
        };
        writer.append_data(&mut header, &entry.archive_name, &mut reader)?;
        drop(reader);
        progress.finish_file(entry.size, true);
    }
    writer.into_inner()?.finish()?;
    Ok(())
}

fn split_archive(
    temporary: &Path,
    requested_destination: &Path,
    volume_size: u64,
    progress: &mut Progress,
) -> Result<(PathBuf, usize, u64), CompressError> {
    let compressed_bytes = temporary.metadata()?.len();
    if compressed_bytes == 0 {
        return Err(CompressError::Message("压缩结果为空，无法创建分卷".into()));
    }
    let volume_count = usize::try_from(compressed_bytes.div_ceil(volume_size))
        .map_err(|_| CompressError::Message("分卷数量过多，请增大每卷大小".into()))?;
    let destination = available_volume_output(requested_destination.to_path_buf(), volume_count);
    let parent = destination
        .parent()
        .ok_or_else(|| CompressError::Message("请选择有效的压缩包保存位置".into()))?;
    let file_name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let mut temporary_volumes = Vec::with_capacity(volume_count);
    let mut final_volumes = Vec::with_capacity(volume_count);

    let operation = (|| -> Result<(), CompressError> {
        let mut input = File::open(temporary)?;
        for index in 1..=volume_count {
            let temporary_volume = parent.join(format!(
                ".{file_name}.{index:03}.azip-{}-part",
                std::process::id()
            ));
            progress.current_file = format!("正在写入第 {index} / {volume_count} 卷");
            progress.emit("splitting");
            temporary_volumes.push(temporary_volume.clone());
            let mut output = File::create(&temporary_volume)?;
            let copied = io::copy(&mut (&mut input).take(volume_size), &mut output)?;
            output.flush()?;
            drop(output);
            if copied == 0 {
                return Err(CompressError::Message("写入分卷失败，请重试".into()));
            }
        }
        drop(input);

        for (index, temporary_volume) in temporary_volumes.iter().enumerate() {
            let final_volume = volume_path(&destination, index + 1);
            fs::rename(temporary_volume, &final_volume)?;
            final_volumes.push(final_volume);
        }
        fs::remove_file(temporary)?;
        Ok(())
    })();

    if operation.is_err() {
        for path in temporary_volumes {
            let _ = fs::remove_file(path);
        }
        for path in final_volumes {
            let _ = fs::remove_file(path);
        }
    }
    operation?;
    Ok((volume_path(&destination, 1), volume_count, compressed_bytes))
}

pub fn compress_paths(
    paths: Vec<PathBuf>,
    destination: PathBuf,
    format: CompressionFormat,
    password: Option<&str>,
    volume_size: Option<u64>,
    channel: ProgressChannel<CompressProgress>,
) -> Result<CompressSummary, CompressError> {
    if let Some(size) = volume_size {
        if matches!(format, CompressionFormat::TarGz) {
            return Err(CompressError::Message("TAR.GZ 格式不支持分卷压缩".into()));
        }
        if !(MIN_VOLUME_SIZE..=MAX_VOLUME_SIZE).contains(&size) {
            return Err(CompressError::Message(
                "每卷大小需在 64 KiB 到 1 TiB 之间".into(),
            ));
        }
    }

    let entries = collect_entries(&paths)?;
    let is_split = volume_size.is_some();
    let destination = if is_split {
        destination
    } else {
        available_output(destination)
    };
    let parent = destination
        .parent()
        .ok_or_else(|| CompressError::Message("请选择有效的压缩包保存位置".into()))?;
    fs::create_dir_all(parent)?;
    let file_name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let temporary = parent.join(format!(".{file_name}.azip-{}-part", std::process::id()));
    let total_bytes = entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .map(|entry| entry.size)
        .sum();
    let total_files = entries.iter().filter(|entry| !entry.is_dir).count();
    let mut progress = Progress::new(channel, total_bytes, total_files);
    let operation = (|| -> Result<(PathBuf, usize, u64), CompressError> {
        match format {
            CompressionFormat::Zip => compress_zip(&entries, &temporary, password, &mut progress)?,
            CompressionFormat::SevenZ => {
                compress_seven_z(&entries, &temporary, password, &mut progress)?
            }
            CompressionFormat::TarGz => {
                compress_tar_gz(&entries, &temporary, password, &mut progress)?
            }
        }
        if let Some(size) = volume_size {
            split_archive(&temporary, &destination, size, &mut progress)
        } else {
            fs::rename(&temporary, &destination)?;
            let compressed_bytes = destination.metadata()?.len();
            Ok((destination.clone(), 1, compressed_bytes))
        }
    })();
    if operation.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    let (output, volume_count, compressed_bytes) = operation?;
    progress.emit("finished");
    Ok(CompressSummary {
        path: output.to_string_lossy().into_owned(),
        compressed_files: total_files,
        source_bytes: total_bytes,
        compressed_bytes,
        volume_count,
        is_split,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{
        extract_archive, open_archive, preview_archive_entry, ConflictPolicy, DirectoryPolicy,
    };
    use std::{
        sync::{atomic::AtomicBool, Arc},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "azip-compress-{name}-{}-{unique}",
                std::process::id()
            ));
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

    fn channel() -> ProgressChannel<CompressProgress> {
        ProgressChannel::new(|_| Ok(()))
    }

    fn create_source(root: &TestDir) -> PathBuf {
        let source = root.join("文档");
        fs::create_dir_all(source.join("nested")).unwrap();
        fs::write(source.join("hello.txt"), "hello AZip").unwrap();
        fs::write(source.join("nested/data.bin"), [1_u8, 2, 3, 4]).unwrap();
        source
    }

    fn create_large_source(root: &TestDir) -> (PathBuf, Vec<u8>) {
        let source = root.join("文档");
        fs::create_dir_all(source.join("nested")).unwrap();
        fs::write(source.join("hello.txt"), "hello AZip").unwrap();
        let mut state = 0x9e37_79b9_u32;
        let data: Vec<u8> = (0..300_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state & 0xff) as u8
            })
            .collect();
        fs::write(source.join("nested/data.bin"), &data).unwrap();
        (source, data)
    }

    fn validate_volumes(summary: &CompressSummary) -> PathBuf {
        assert!(summary.is_split);
        assert!(summary.volume_count >= 2);
        let first = PathBuf::from(&summary.path);
        let first_name = first.file_name().unwrap().to_string_lossy();
        let archive_name = first_name.strip_suffix(".001").unwrap();
        let base = first.with_file_name(archive_name);
        let mut total_bytes = 0;
        for index in 1..=summary.volume_count {
            let path = volume_path(&base, index);
            let length = path.metadata().unwrap().len();
            assert!(length > 0 && length <= MIN_VOLUME_SIZE);
            if index < summary.volume_count {
                assert_eq!(length, MIN_VOLUME_SIZE);
            }
            total_bytes += length;
        }
        assert_eq!(total_bytes, summary.compressed_bytes);
        assert!(!base.exists());
        first
    }

    fn verify_split_round_trip(summary: &CompressSummary, password: Option<&str>, expected: &[u8]) {
        let first = validate_volumes(summary);
        let info = open_archive(first.clone(), password).unwrap();
        assert_eq!(info.path, summary.path);
        assert!(info.is_split);
        assert_eq!(info.volume_count, summary.volume_count);
        assert_eq!(info.compressed_size, summary.compressed_bytes);
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/hello.txt"));
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/nested/data.bin"));
        let extracted = PathBuf::from(format!("{}.extracted", summary.path));
        extract_archive(
            first.clone(),
            extracted.clone(),
            false,
            None,
            password,
            ConflictPolicy::Overwrite,
            DirectoryPolicy::Overwrite,
            Arc::new(AtomicBool::new(false)),
            ProgressChannel::new(|_| Ok(())),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extracted.join("文档/hello.txt")).unwrap(),
            "hello AZip"
        );
        assert_eq!(
            fs::read(extracted.join("文档/nested/data.bin")).unwrap(),
            expected
        );

        let selected = info
            .entries
            .iter()
            .find(|entry| entry.path == "文档/nested/data.bin")
            .unwrap();
        let selected_output = PathBuf::from(format!("{}.selected", summary.path));
        let selected_summary = extract_archive(
            first.clone(),
            selected_output.clone(),
            false,
            Some(vec![selected.id.clone()]),
            password,
            ConflictPolicy::Overwrite,
            DirectoryPolicy::Overwrite,
            Arc::new(AtomicBool::new(false)),
            ProgressChannel::new(|_| Ok(())),
        )
        .unwrap();
        assert_eq!(
            selected_summary.extracted_files, 1,
            "选中条目：{selected:?}；全部分卷条目：{:#?}",
            info.entries
        );
        assert_eq!(
            fs::read(selected_output.join("文档/nested/data.bin")).unwrap(),
            expected
        );
        assert!(!selected_output.join("文档/hello.txt").exists());

        let (preview, preview_directory) =
            preview_archive_entry(first, &selected.id, password).unwrap();
        assert_eq!(fs::read(preview).unwrap(), expected);
        assert!(!preview_directory.join("文档/hello.txt").exists());
        fs::remove_dir_all(preview_directory).unwrap();
    }

    #[test]
    fn creates_zip_with_folder_and_round_trips() {
        let root = TestDir::new("zip");
        let source = create_source(&root);
        let output = root.join("output.zip");
        let summary = compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::Zip,
            None,
            None,
            channel(),
        )
        .unwrap();
        assert_eq!(summary.compressed_files, 2);
        let info = open_archive(output, None).unwrap();
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/hello.txt"));
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/nested/data.bin"));
    }

    #[test]
    fn creates_encrypted_zip_and_round_trips() {
        let root = TestDir::new("zip-password");
        let source = create_source(&root);
        let output = root.join("encrypted.zip");
        compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::Zip,
            Some("secret"),
            None,
            channel(),
        )
        .unwrap();
        let info = open_archive(output, Some("secret")).unwrap();
        assert!(info
            .entries
            .iter()
            .filter(|entry| !entry.is_dir)
            .all(|entry| entry.encrypted));
    }

    #[test]
    fn creates_seven_z_with_folder_and_round_trips() {
        let root = TestDir::new("seven-z");
        let source = create_source(&root);
        let output = root.join("output.7z");
        let summary = compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::SevenZ,
            None,
            None,
            channel(),
        )
        .unwrap();
        assert_eq!(summary.compressed_files, 2);
        let info = open_archive(output, None).unwrap();
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/hello.txt"));
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/nested/data.bin"));
    }

    #[test]
    fn creates_tar_gz_with_folder_and_round_trips() {
        let root = TestDir::new("tar-gz");
        let source = create_source(&root);
        let output = root.join("output.tar.gz");
        let summary = compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::TarGz,
            None,
            None,
            channel(),
        )
        .unwrap();
        assert_eq!(summary.compressed_files, 2);
        let info = open_archive(output.clone(), None).unwrap();
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/hello.txt"));
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/nested/data.bin"));

        let extracted = root.join("extracted");
        extract_archive(
            output,
            extracted.clone(),
            false,
            None,
            None,
            ConflictPolicy::Overwrite,
            DirectoryPolicy::Overwrite,
            Arc::new(AtomicBool::new(false)),
            ProgressChannel::new(|_| Ok(())),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extracted.join("文档/hello.txt")).unwrap(),
            "hello AZip"
        );
        assert_eq!(
            fs::read(extracted.join("文档/nested/data.bin")).unwrap(),
            [1_u8, 2, 3, 4]
        );
    }

    #[test]
    fn creates_encrypted_seven_z_and_round_trips() {
        let root = TestDir::new("seven-z-password");
        let source = create_source(&root);
        let output = root.join("encrypted.7z");
        compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::SevenZ,
            Some("secret"),
            None,
            channel(),
        )
        .unwrap();
        let info = open_archive(output, Some("secret")).unwrap();
        assert!(info
            .entries
            .iter()
            .any(|entry| entry.path == "文档/hello.txt"));
    }

    #[test]
    fn preserves_existing_archive_by_renaming() {
        let root = TestDir::new("rename");
        let source = create_source(&root);
        let output = root.join("output.zip");
        fs::write(&output, "keep me").unwrap();
        let summary = compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::Zip,
            None,
            None,
            channel(),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(output).unwrap(), "keep me");
        assert_eq!(summary.path, root.join("output (2).zip").to_string_lossy());
    }

    #[test]
    fn preserves_existing_tar_gz_extension_when_renaming() {
        let root = TestDir::new("rename-tar-gz");
        let source = create_source(&root);
        let output = root.join("output.tar.gz");
        fs::write(&output, "keep me").unwrap();
        let summary = compress_paths(
            vec![source],
            output.clone(),
            CompressionFormat::TarGz,
            None,
            None,
            channel(),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(output).unwrap(), "keep me");
        assert_eq!(
            summary.path,
            root.join("output (2).tar.gz").to_string_lossy()
        );
        assert!(!summary.is_split);
        assert_eq!(summary.volume_count, 1);
    }

    #[test]
    fn creates_encrypted_split_zip_and_round_trips() {
        let root = TestDir::new("split-zip");
        let (source, expected) = create_large_source(&root);
        let output = root.join("output.zip");
        let summary = compress_paths(
            vec![source],
            output,
            CompressionFormat::Zip,
            Some("secret"),
            Some(MIN_VOLUME_SIZE),
            channel(),
        )
        .unwrap();
        assert_eq!(summary.path, root.join("output.zip.001").to_string_lossy());
        verify_split_round_trip(&summary, Some("secret"), &expected);
    }

    #[test]
    fn creates_encrypted_split_seven_z_and_round_trips() {
        let root = TestDir::new("split-seven-z");
        let (source, expected) = create_large_source(&root);
        let output = root.join("output.7z");
        let summary = compress_paths(
            vec![source],
            output,
            CompressionFormat::SevenZ,
            Some("secret"),
            Some(MIN_VOLUME_SIZE),
            channel(),
        )
        .unwrap();
        assert_eq!(summary.path, root.join("output.7z.001").to_string_lossy());
        verify_split_round_trip(&summary, Some("secret"), &expected);
    }

    #[test]
    fn preserves_all_existing_split_volumes_by_renaming() {
        let root = TestDir::new("split-rename");
        let (source, _) = create_large_source(&root);
        let output = root.join("output.zip");
        fs::write(root.join("output.zip.001"), "keep first").unwrap();
        fs::write(root.join("output (2).zip.003"), "keep third").unwrap();
        let summary = compress_paths(
            vec![source],
            output,
            CompressionFormat::Zip,
            None,
            Some(MIN_VOLUME_SIZE),
            channel(),
        )
        .unwrap();
        assert_eq!(
            summary.path,
            root.join("output (3).zip.001").to_string_lossy()
        );
        assert_eq!(
            fs::read_to_string(root.join("output.zip.001")).unwrap(),
            "keep first"
        );
        assert_eq!(
            fs::read_to_string(root.join("output (2).zip.003")).unwrap(),
            "keep third"
        );
    }

    #[test]
    fn rejects_invalid_volume_settings() {
        let root = TestDir::new("split-invalid");
        let source = create_source(&root);
        let tar = compress_paths(
            vec![source.clone()],
            root.join("output.tar.gz"),
            CompressionFormat::TarGz,
            None,
            Some(MIN_VOLUME_SIZE),
            channel(),
        )
        .unwrap_err();
        assert!(tar.to_string().contains("不支持分卷"));
        let small = compress_paths(
            vec![source],
            root.join("output.zip"),
            CompressionFormat::Zip,
            None,
            Some(1024),
            channel(),
        )
        .unwrap_err();
        assert!(small.to_string().contains("64 KiB"));
        assert!(!root.join("output.zip.001").exists());
    }

    #[test]
    fn official_7zz_validates_encrypted_split_archives() {
        let tool = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../artifacts/7zip/7zz");
        if !tool.exists() {
            eprintln!("未提供官方 7zz，跳过额外互操作性校验；内部合并与解压测试仍会执行");
            return;
        }
        let root = TestDir::new("split-7zz");
        for (format, extension) in [
            (CompressionFormat::Zip, "zip"),
            (CompressionFormat::SevenZ, "7z"),
        ] {
            let (source, _) = create_large_source(&root);
            let output = root.join(format!("official.{extension}"));
            let summary = compress_paths(
                vec![source],
                output,
                format,
                Some("secret"),
                Some(MIN_VOLUME_SIZE),
                channel(),
            )
            .unwrap();
            let output = std::process::Command::new(&tool)
                .arg("t")
                .arg("-psecret")
                .arg(&summary.path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "7zz 校验失败：\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
