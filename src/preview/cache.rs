use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use super::model::{PreviewKind, PreviewRequest, PreviewResult};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    path: String,
    len: u64,
    modified: u128,
    max_image_pixels: u32,
    animate_gif: bool,
    text_max_bytes: u64,
    text_max_lines: u32,
    render_markdown: bool,
}

pub struct PreviewCache {
    max_entries: usize,
    max_bytes: u64,
    order: VecDeque<CacheKey>,
    map: HashMap<CacheKey, (PreviewResult, u64)>,
    total_bytes: u64,
}

impl PreviewCache {
    pub fn new(max_entries: usize, max_bytes: u64) -> Self {
        Self {
            max_entries,
            max_bytes,
            order: VecDeque::new(),
            map: HashMap::new(),
            total_bytes: 0,
        }
    }

    pub fn count(&self) -> usize {
        self.map.len()
    }

    pub fn key_for(request: &PreviewRequest) -> Option<CacheKey> {
        let path = Path::new(&request.path);
        let meta = if path.is_dir() {
            fs::metadata(path).ok()?
        } else {
            fs::metadata(path).ok()?
        };
        if !meta.is_file() && !meta.is_dir() {
            return None;
        }
        let len = if meta.is_file() { meta.len() } else { 0 };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Some(CacheKey {
            path: request.path.to_uppercase(),
            len,
            modified,
            max_image_pixels: request.max_image_pixels,
            animate_gif: request.animate_gif,
            text_max_bytes: request.text_max_bytes,
            text_max_lines: request.text_max_lines,
            render_markdown: request.render_markdown,
        })
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<PreviewResult> {
        if self.map.contains_key(key) {
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                if let Some(existing) = self.order.remove(pos) {
                    self.order.push_front(existing);
                }
            }
            return self.map.get(key).map(|(value, _)| value.clone());
        }
        None
    }

    pub fn insert(&mut self, key: CacheKey, value: PreviewResult) {
        if matches!(value.kind, PreviewKind::Error) || value.is_placeholder {
            return;
        }
        let cost = value.cost();
        if cost > self.max_bytes {
            return;
        }
        if let Some((_, old)) = self.map.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old);
            self.order.retain(|k| k != &key);
        }
        self.order.push_front(key.clone());
        self.map.insert(key, (value, cost));
        self.total_bytes += cost;
        while self.map.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(old) = self.order.pop_back() else { break };
            if let Some((_, cost)) = self.map.remove(&old) {
                self.total_bytes = self.total_bytes.saturating_sub(cost);
            }
        }
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
        self.total_bytes = 0;
    }
}

impl Default for PreviewCache {
    fn default() -> Self {
        Self::new(24, 160 * 1024 * 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(path: &str) -> PreviewRequest {
        PreviewRequest {
            path: path.to_string(),
            max_image_pixels: 800,
            dpi_scale: 1.0,
            animate_gif: true,
            text_max_bytes: 1024,
            text_max_lines: 10,
            render_markdown: true,
        }
    }

    #[test]
    fn lru_evicts_the_oldest_entry() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        for i in 0..3 {
            let path = dir.path().join(format!("f{i}.txt"));
            std::fs::write(&path, format!("hello {i}")).unwrap();
            paths.push(path);
        }
        let mut cache = PreviewCache::new(2, 10_000_000);
        for path in &paths {
            let request = req(&path.to_string_lossy());
            let key = PreviewCache::key_for(&request).unwrap();
            let mut result = PreviewResult::unsupported(request.path.clone());
            result.kind = PreviewKind::Text;
            result.text = Some(Arc::from("x"));
            cache.insert(key, result);
        }
        assert_eq!(cache.count(), 2);
        let first = req(&paths[0].to_string_lossy());
        assert!(cache.get(&PreviewCache::key_for(&first).unwrap()).is_none());
    }

    use std::sync::Arc;
}
