use flate2::{write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use sevenz_rust2::{encoder_options::AesEncoderOptions, ArchiveWriter, EncoderMethod, Password};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tauri::ipc::Channel;
use zip::{write::SimpleFileOptions, ZipWriter};

const COPY_BUFFER_SIZE: usize = 128 * 1024;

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
    pub path: String,
    pub compressed_files: usize,
    pub source_bytes: u64,
    pub compressed_bytes: u64,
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
    channel: Channel<CompressProgress>,
    current_file: String,
    processed_bytes: u64,
    total_bytes: u64,
    completed_files: usize,
    total_files: usize,
}

impl Progress {
    fn new(channel: Channel<CompressProgress>, total_bytes: u64, total_files: usize) -> Self {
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
            if self.total_files == 0 { 100.0 } else { self.completed_files as f64 * 100.0 / self.total_files as f64 }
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

fn collect_source(path: &Path, archive_name: String, entries: &mut Vec<SourceEntry>) -> Result<(), CompressError> {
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
            return Err(CompressError::Message(format!("请使用完整文件路径：{}", path.to_string_lossy())));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.is_empty() {
            return Err(CompressError::Message(format!("无法压缩该位置：{}", path.to_string_lossy())));
        }
        if !names.insert(name.clone()) {
            return Err(CompressError::Message(format!("所选内容包含同名项目“{name}”，请分别压缩")));
        }
        collect_source(path, name, &mut entries)?;
    }
    if entries.is_empty() {
        return Err(CompressError::Message("所选位置没有可压缩的普通文件或文件夹".into()));
    }
    Ok(entries)
}

fn available_output(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, extension) = if file_name.to_lowercase().ends_with(".tar.gz") {
        (file_name[..file_name.len() - 7].to_string(), file_name[file_name.len() - 7..].to_string())
    } else {
        (
            path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            path.extension().map(|value| format!(".{}", value.to_string_lossy())).unwrap_or_default(),
        )
    };
    for index in 2..100_000 {
        let candidate = parent.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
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
        Some(value) if !value.is_empty() => options.with_aes_encryption(zip::AesMode::Aes256, value),
        _ => options,
    };
    for entry in entries {
        progress.start(&entry.archive_name);
        if entry.is_dir {
            writer.add_directory(format!("{}/", entry.archive_name.trim_end_matches('/')), options)?;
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
        let archive_entry = sevenz_rust2::ArchiveEntry::from_path(&entry.source, entry.archive_name.clone());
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
        let mut reader = ProgressReader { input: File::open(&entry.source)?, progress };
        writer.append_data(&mut header, &entry.archive_name, &mut reader)?;
        drop(reader);
        progress.finish_file(entry.size, true);
    }
    writer.into_inner()?.finish()?;
    Ok(())
}

pub fn compress_paths(
    paths: Vec<PathBuf>,
    destination: PathBuf,
    format: CompressionFormat,
    password: Option<&str>,
    channel: Channel<CompressProgress>,
) -> Result<CompressSummary, CompressError> {
    let entries = collect_entries(&paths)?;
    let destination = available_output(destination);
    let parent = destination.parent().ok_or_else(|| CompressError::Message("请选择有效的压缩包保存位置".into()))?;
    fs::create_dir_all(parent)?;
    let file_name = destination.file_name().unwrap_or_default().to_string_lossy();
    let temporary = parent.join(format!(".{file_name}.azip-{}-part", std::process::id()));
    let total_bytes = entries.iter().filter(|entry| !entry.is_dir).map(|entry| entry.size).sum();
    let total_files = entries.iter().filter(|entry| !entry.is_dir).count();
    let mut progress = Progress::new(channel, total_bytes, total_files);
    let operation = (|| -> Result<(), CompressError> {
        match format {
            CompressionFormat::Zip => compress_zip(&entries, &temporary, password, &mut progress)?,
            CompressionFormat::SevenZ => compress_seven_z(&entries, &temporary, password, &mut progress)?,
            CompressionFormat::TarGz => compress_tar_gz(&entries, &temporary, password, &mut progress)?,
        }
        fs::rename(&temporary, &destination)?;
        Ok(())
    })();
    if operation.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    operation?;
    progress.emit("finished");
    Ok(CompressSummary {
        path: destination.to_string_lossy().into_owned(),
        compressed_files: total_files,
        source_bytes: total_bytes,
        compressed_bytes: destination.metadata()?.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{extract_archive, open_archive, ConflictPolicy, DirectoryPolicy};
    use std::{
        sync::{atomic::AtomicBool, Arc},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("azip-compress-{name}-{}-{unique}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn join(&self, path: &str) -> PathBuf {
            self.0.join(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn channel() -> Channel<CompressProgress> {
        Channel::new(|_| Ok(()))
    }

    fn create_source(root: &TestDir) -> PathBuf {
        let source = root.join("文档");
        fs::create_dir_all(source.join("nested")).unwrap();
        fs::write(source.join("hello.txt"), "hello AZip").unwrap();
        fs::write(source.join("nested/data.bin"), [1_u8, 2, 3, 4]).unwrap();
        source
    }

    #[test]
    fn creates_zip_with_folder_and_round_trips() {
        let root = TestDir::new("zip");
        let source = create_source(&root);
        let output = root.join("output.zip");
        let summary = compress_paths(vec![source], output.clone(), CompressionFormat::Zip, None, channel()).unwrap();
        assert_eq!(summary.compressed_files, 2);
        let info = open_archive(output, None).unwrap();
        assert!(info.entries.iter().any(|entry| entry.path == "文档/hello.txt"));
        assert!(info.entries.iter().any(|entry| entry.path == "文档/nested/data.bin"));
    }

    #[test]
    fn creates_encrypted_zip_and_round_trips() {
        let root = TestDir::new("zip-password");
        let source = create_source(&root);
        let output = root.join("encrypted.zip");
        compress_paths(vec![source], output.clone(), CompressionFormat::Zip, Some("secret"), channel()).unwrap();
        let info = open_archive(output, Some("secret")).unwrap();
        assert!(info.entries.iter().filter(|entry| !entry.is_dir).all(|entry| entry.encrypted));
    }

    #[test]
    fn creates_seven_z_with_folder_and_round_trips() {
        let root = TestDir::new("seven-z");
        let source = create_source(&root);
        let output = root.join("output.7z");
        let summary = compress_paths(vec![source], output.clone(), CompressionFormat::SevenZ, None, channel()).unwrap();
        assert_eq!(summary.compressed_files, 2);
        let info = open_archive(output, None).unwrap();
        assert!(info.entries.iter().any(|entry| entry.path == "文档/hello.txt"));
        assert!(info.entries.iter().any(|entry| entry.path == "文档/nested/data.bin"));
    }

    #[test]
    fn creates_tar_gz_with_folder_and_round_trips() {
        let root = TestDir::new("tar-gz");
        let source = create_source(&root);
        let output = root.join("output.tar.gz");
        let summary = compress_paths(vec![source], output.clone(), CompressionFormat::TarGz, None, channel()).unwrap();
        assert_eq!(summary.compressed_files, 2);
        let info = open_archive(output.clone(), None).unwrap();
        assert!(info.entries.iter().any(|entry| entry.path == "文档/hello.txt"));
        assert!(info.entries.iter().any(|entry| entry.path == "文档/nested/data.bin"));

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
            Channel::new(|_| Ok(())),
        ).unwrap();
        assert_eq!(fs::read_to_string(extracted.join("文档/hello.txt")).unwrap(), "hello AZip");
        assert_eq!(fs::read(extracted.join("文档/nested/data.bin")).unwrap(), [1_u8, 2, 3, 4]);
    }

    #[test]
    fn creates_encrypted_seven_z_and_round_trips() {
        let root = TestDir::new("seven-z-password");
        let source = create_source(&root);
        let output = root.join("encrypted.7z");
        compress_paths(vec![source], output.clone(), CompressionFormat::SevenZ, Some("secret"), channel()).unwrap();
        let info = open_archive(output, Some("secret")).unwrap();
        assert!(info.entries.iter().any(|entry| entry.path == "文档/hello.txt"));
    }

    #[test]
    fn preserves_existing_archive_by_renaming() {
        let root = TestDir::new("rename");
        let source = create_source(&root);
        let output = root.join("output.zip");
        fs::write(&output, "keep me").unwrap();
        let summary = compress_paths(vec![source], output.clone(), CompressionFormat::Zip, None, channel()).unwrap();
        assert_eq!(fs::read_to_string(output).unwrap(), "keep me");
        assert_eq!(summary.path, root.join("output (2).zip").to_string_lossy());
    }

    #[test]
    fn preserves_existing_tar_gz_extension_when_renaming() {
        let root = TestDir::new("rename-tar-gz");
        let source = create_source(&root);
        let output = root.join("output.tar.gz");
        fs::write(&output, "keep me").unwrap();
        let summary = compress_paths(vec![source], output.clone(), CompressionFormat::TarGz, None, channel()).unwrap();
        assert_eq!(fs::read_to_string(output).unwrap(), "keep me");
        assert_eq!(summary.path, root.join("output (2).tar.gz").to_string_lossy());
    }
}
