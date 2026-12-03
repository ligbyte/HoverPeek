use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::image::ImagePreview;
use super::model::{
    Entry, PreviewKind, PreviewRequest, PreviewResult, archive_image_extensions, has_ext,
};
use crate::textutil;

const MAX_ENTRIES: usize = 2000;
const MAX_CACHED_IMAGES: usize = 8;

const EXTENSIONS: &[&str] = &[
    ".zip", ".rar", ".7z", ".tar", ".gz", ".tgz", ".bz2", ".xz", ".lz", ".lzma", ".tbz", ".tbz2",
    ".txz",
];

struct RawEntry {
    key: String,
    size: u64,
    is_dir: bool,
    modified: String,
}

pub struct ArchivePreview {
    cached_archive: Mutex<String>,
    images: Mutex<Vec<(String, PreviewResult)>>,
}

impl ArchivePreview {
    pub fn new() -> Self {
        Self {
            cached_archive: Mutex::new(String::new()),
            images: Mutex::new(Vec::new()),
        }
    }

    pub fn can_handle(path: &str) -> bool {
        let lower = path.to_ascii_lowercase();
        EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
    }

    pub fn generate(&self, request: &PreviewRequest) -> PreviewResult {
        match list_archive(Path::new(&request.path)) {
            Ok(raw) => {
                self.invalidate(&request.path);
                let file_size = std::fs::metadata(&request.path).map(|m| m.len()).unwrap_or(0);
                PreviewResult {
                    kind: PreviewKind::Archive,
                    entries: Some(Arc::from(to_entries(raw))),
                    source_path: Some(request.path.clone()),
                    file_size,
                    ..PreviewResult::empty()
                }
            }
            Err(err) => PreviewResult::from_error(&request.path, err, String::new()),
        }
    }

    pub fn preview_entry(&self, archive_path: &str, entry_path: &str, template: &PreviewRequest) -> PreviewResult {
        self.invalidate(archive_path);
        if let Some(found) = self
            .images
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(entry_path))
            .map(|(_, result)| result.clone())
        {
            return found;
        }
        let result = match extract_entry(Path::new(archive_path), entry_path) {
            Ok(bytes) => {
                let mut request = template.clone();
                request.path = entry_path.to_string();
                if has_ext(entry_path, archive_image_extensions()) || textutil::extension(Path::new(entry_path)) == ".svg" {
                    ImagePreview::from_bytes(&bytes, &request)
                } else if super::text::TextPreview::can_handle(entry_path) {
                    preview_text_bytes(&bytes, &request)
                } else {
                    PreviewResult::unsupported(entry_path)
                }
            }
            Err(err) => PreviewResult::from_error(entry_path, err, String::new()),
        };
        if result.kind != PreviewKind::Error {
            let mut images = self.images.lock().unwrap_or_else(|e| e.into_inner());
            if images.len() >= MAX_CACHED_IMAGES {
                images.clear();
            }
            images.push((entry_path.to_string(), result.clone()));
        }
        result
    }

    fn invalidate(&self, archive_path: &str) {
        let mut current = self.cached_archive.lock().unwrap_or_else(|e| e.into_inner());
        if !current.eq_ignore_ascii_case(archive_path) {
            *current = archive_path.to_string();
            self.images.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
}

fn preview_text_bytes(bytes: &[u8], request: &PreviewRequest) -> PreviewResult {
    let dir = std::env::temp_dir().join("peek-archive-entry");
    let _ = std::fs::create_dir_all(&dir);
    let name = Path::new(&request.path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("entry.txt");
    let path = dir.join(format!("{}-{name}", std::process::id()));
    if std::fs::write(&path, bytes).is_err() {
        return PreviewResult::unsupported(&request.path);
    }
    let mut req = request.clone();
    req.path = path.to_string_lossy().to_string();
    let mut result = super::text::TextPreview::generate(&req);
    result.source_path = Some(request.path.clone());
    let _ = std::fs::remove_file(path);
    result
}

fn to_entries(raw: Vec<RawEntry>) -> Vec<Entry> {
    let mut prefixes = std::collections::HashSet::new();
    for entry in &raw {
        if entry.is_dir {
            continue;
        }
        let mut parent = parent_key(&entry.key);
        while !parent.is_empty() {
            let marked = if parent.ends_with('/') { parent.clone() } else { format!("{parent}/") };
            if !prefixes.insert(marked) {
                break;
            }
            parent = parent_key(&parent);
        }
    }
    let mut entries = Vec::new();
    for entry in raw {
        if entries.len() >= MAX_ENTRIES {
            break;
        }
        if entry.is_dir {
            let mut dir_key = entry.key.replace('\\', "/");
            if !dir_key.ends_with('/') {
                dir_key.push('/');
            }
            if !prefixes.contains(&dir_key) {
                continue;
            }
        }
        let key = entry.key.replace('\\', "/");
        entries.push(Entry {
            name: file_name(&key),
            full_path: key.clone(),
            size: entry.size,
            is_directory: entry.is_dir,
            is_image: !entry.is_dir && has_ext(&key, archive_image_extensions()),
            modified: entry.modified,
        });
    }
    entries.sort_by(|a, b| a.full_path.to_lowercase().cmp(&b.full_path.to_lowercase()));
    entries
}

fn parent_key(key: &str) -> String {
    let key = key.trim_end_matches(['/', '\\']);
    match key.rsplit_once(['/', '\\']) {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    }
}

fn file_name(key: &str) -> String {
    let trimmed = key.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn list_archive(path: &Path) -> Result<Vec<RawEntry>, String> {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".zip") {
        return list_zip(path);
    }
    if lower.ends_with(".7z") {
        return list_7z(path);
    }
    if lower.ends_with(".rar") {
        return list_rar(path);
    }
    if is_tar(&lower) {
        let reader = open_tar_reader(path)?;
        return list_tar(reader);
    }
    list_single_compressed(path)
}

fn is_tar(lower: &str) -> bool {
    lower.ends_with(".tar")
        || lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".tar.bz2")
        || lower.ends_with(".tbz")
        || lower.ends_with(".tbz2")
        || lower.ends_with(".tar.xz")
        || lower.ends_with(".txz")
        || lower.ends_with(".tar.lzma")
        || lower.ends_with(".tar.lz")
}

fn list_zip(path: &Path) -> Result<Vec<RawEntry>, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|err| err.to_string())?;
        let modified = entry.last_modified().map(zip_time).unwrap_or_default();
        entries.push(RawEntry {
            key: entry.name().replace('\\', "/"),
            size: entry.size(),
            is_dir: entry.is_dir(),
            modified,
        });
    }
    Ok(entries)
}

fn zip_time(dt: zip::DateTime) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}", dt.year(), dt.month(), dt.day(), dt.hour(), dt.minute())
}

fn nt_time_string(time: sevenz_rust2::NtTime) -> String {
    let raw: u64 = time.into();
    const EPOCH_DIFF: u64 = 11_644_473_600_000_0000;
    if raw < EPOCH_DIFF {
        return String::new();
    }
    let secs = ((raw - EPOCH_DIFF) / 10_000_000) as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn list_7z(path: &Path) -> Result<Vec<RawEntry>, String> {
    let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
        .map_err(|err| err.to_string())?;
    let mut entries = Vec::new();
    for file in reader.archive().files.iter() {
        entries.push(RawEntry {
            key: file.name().replace('\\', "/"),
            size: file.size(),
            is_dir: file.is_directory(),
            modified: nt_time_string(file.last_modified_date()),
        });
    }
    let _ = &mut reader;
    Ok(entries)
}

fn list_rar(path: &Path) -> Result<Vec<RawEntry>, String> {
    let archive = rars::ArchiveReader::read_path(path).map_err(|err| err.to_string())?;
    let mut entries = Vec::new();
    for member in archive.members() {
        let modified = member
            .meta
            .modification_time()
            .and_then(|ts| chrono::DateTime::from_timestamp(ts.unix_seconds(), ts.nanoseconds()))
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        entries.push(RawEntry {
            key: member.meta.name_lossy().replace('\\', "/"),
            size: member.meta.unpacked_size,
            is_dir: member.meta.is_directory,
            modified,
        });
    }
    Ok(entries)
}

fn list_tar<R: Read>(reader: R) -> Result<Vec<RawEntry>, String> {
    let mut archive = tar::Archive::new(reader);
    let mut entries = Vec::new();
    for entry in archive.entries().map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let key = entry.path().map_err(|err| err.to_string())?.to_string_lossy().replace('\\', "/");
        let modified = entry
            .header()
            .mtime()
            .ok()
            .and_then(|secs| chrono::DateTime::from_timestamp(secs as i64, 0))
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        entries.push(RawEntry {
            key,
            size: entry.size(),
            is_dir: entry.header().entry_type().is_dir(),
            modified,
        });
    }
    Ok(entries)
}

fn list_single_compressed(path: &Path) -> Result<Vec<RawEntry>, String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_string();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    Ok(vec![RawEntry {
        key: name,
        size,
        is_dir: false,
        modified: String::new(),
    }])
}

fn open_tar_reader(path: &Path) -> Result<Box<dyn Read + Send>, String> {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    let file = File::open(path).map_err(|err| err.to_string())?;
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        return Ok(Box::new(flate2::read::GzDecoder::new(file)));
    }
    if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz") || lower.ends_with(".tbz2") {
        return Ok(Box::new(bzip2::read::BzDecoder::new(file)));
    }
    if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        return Ok(Box::new(decode_xz(file)?));
    }
    if lower.ends_with(".tar.lzma") || lower.ends_with(".tar.lz") {
        return Ok(Box::new(decode_lzma(file)?));
    }
    Ok(Box::new(file))
}

fn decode_xz(file: File) -> Result<Cursor<Vec<u8>>, String> {
    let mut output = Vec::new();
    lzma_rs::xz_decompress(&mut std::io::BufReader::new(file), &mut output).map_err(|err| err.to_string())?;
    Ok(Cursor::new(output))
}

fn decode_lzma(file: File) -> Result<Cursor<Vec<u8>>, String> {
    let mut output = Vec::new();
    let mut input = std::io::BufReader::new(file);
    if lzma_rs::lzma_decompress(&mut input, &mut output).is_err() {
        return Err("failed to decode lzma/lzip stream".into());
    }
    Ok(Cursor::new(output))
}

fn extract_entry(path: &Path, entry: &str) -> Result<Vec<u8>, String> {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".zip") {
        let file = File::open(path).map_err(|err| err.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
        let names = [entry.to_string(), entry.trim_start_matches('/').to_string()];
        for name in names {
            if let Ok(mut found) = archive.by_name(&name) {
                let mut buf = Vec::new();
                found.read_to_end(&mut buf).map_err(|err| err.to_string())?;
                return Ok(buf);
            }
        }
        return Err(format!("missing archive entry: {entry}"));
    }
    if lower.ends_with(".7z") {
        let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
            .map_err(|err| err.to_string())?;
        return reader.read_file(entry).map_err(|err| err.to_string());
    }
    if lower.ends_with(".rar") {
        let archive = rars::ArchiveReader::read_path(path).map_err(|err| err.to_string())?;
        return archive
            .read_member(entry.as_bytes(), None)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("missing archive entry: {entry}"));
    }
    if is_tar(&lower) {
        let reader = open_tar_reader(path)?;
        let mut archive = tar::Archive::new(reader);
        for item in archive.entries().map_err(|err| err.to_string())? {
            let mut item = item.map_err(|err| err.to_string())?;
            let key = item.path().map_err(|err| err.to_string())?.to_string_lossy().replace('\\', "/");
            if key.eq_ignore_ascii_case(entry) {
                let mut buf = Vec::new();
                item.read_to_end(&mut buf).map_err(|err| err.to_string())?;
                return Ok(buf);
            }
        }
        return Err(format!("missing archive entry: {entry}"));
    }
    decode_single(path)
}

fn decode_single(path: &Path) -> Result<Vec<u8>, String> {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    let file = File::open(path).map_err(|err| err.to_string())?;
    if lower.ends_with(".gz") || lower.ends_with(".tgz") {
        let mut decoder = flate2::read::GzDecoder::new(file);
        let mut buf = Vec::new();
        decoder.read_to_end(&mut buf).map_err(|err| err.to_string())?;
        return Ok(buf);
    }
    if lower.ends_with(".bz2") {
        let mut decoder = bzip2::read::BzDecoder::new(file);
        let mut buf = Vec::new();
        decoder.read_to_end(&mut buf).map_err(|err| err.to_string())?;
        return Ok(buf);
    }
    if lower.ends_with(".xz") {
        return Ok(decode_xz(file)?.into_inner());
    }
    if lower.ends_with(".lzma") || lower.ends_with(".lz") {
        return Ok(decode_lzma(file)?.into_inner());
    }
    Err("unsupported archive".into())
}
