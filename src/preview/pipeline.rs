use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use super::archive::ArchivePreview;
use super::cache::{CacheKey, PreviewCache};
use super::folder::FolderPreview;
use super::image::ImagePreview;
use super::model::{PreviewKind, PreviewOptions, PreviewRequest, PreviewResult, ThumbnailSource};
use super::svg::SvgPreview;
use super::text::TextPreview;
use super::video::VideoPreview;
use crate::i18n;
use crate::imaging::to_physical_pixels;

pub(crate) struct Slot<T> {
    value: Mutex<Option<T>>,
    cv: Condvar,
}

impl<T> Slot<T> {
    fn new() -> Self {
        Self { value: Mutex::new(None), cv: Condvar::new() }
    }

    fn set(&self, value: T) {
        *self.value.lock().unwrap_or_else(|err| err.into_inner()) = Some(value);
        self.cv.notify_all();
    }

    fn get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.value.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    fn wait(&self) -> T
    where
        T: Clone,
    {
        let mut guard = self.value.lock().unwrap_or_else(|err| err.into_inner());
        while guard.is_none() {
            guard = self.cv.wait(guard).unwrap_or_else(|err| err.into_inner());
        }
        guard.clone().expect("slot filled")
    }
}

struct Permits {
    available: Mutex<usize>,
    cv: Condvar,
}

impl Permits {
    fn new(n: usize) -> Self {
        Self { available: Mutex::new(n), cv: Condvar::new() }
    }

    fn acquire(&self) {
        let mut guard = self.available.lock().unwrap_or_else(|err| err.into_inner());
        while *guard == 0 {
            guard = self.cv.wait(guard).unwrap_or_else(|err| err.into_inner());
        }
        *guard -= 1;
    }

    fn release(&self) {
        let mut guard = self.available.lock().unwrap_or_else(|err| err.into_inner());
        *guard += 1;
        self.cv.notify_one();
    }
}

pub struct PreviewPipeline {
    cache: Mutex<PreviewCache>,
    in_flight: Mutex<HashMap<CacheKey, Arc<Slot<PreviewResult>>>>,
    permits: Arc<Permits>,
    options: Mutex<PreviewOptions>,
    archive: ArchivePreview,
    shell: Arc<dyn ThumbnailSource>,
    resolver: Arc<dyn Fn(i32, i32) -> Option<String> + Send + Sync>,
}

pub struct PreviewSession {
    pub x: i32,
    pub y: i32,
    pub dpi_scale: f64,
    pub(crate) path: Arc<Slot<Option<String>>>,
    pub(crate) quick: Arc<Slot<Option<PreviewResult>>>,
    pub(crate) full: Arc<Slot<Option<PreviewResult>>>,
}

impl PreviewSession {
    pub fn path_now(&self) -> Option<Option<String>> {
        self.path.get()
    }

    pub fn quick_now(&self) -> Option<Option<PreviewResult>> {
        self.quick.get()
    }

    pub fn full_now(&self) -> Option<Option<PreviewResult>> {
        self.full.get()
    }
}

impl PreviewPipeline {
    pub fn new(
        shell: Arc<dyn ThumbnailSource>,
        resolver: Arc<dyn Fn(i32, i32) -> Option<String> + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            cache: Mutex::new(PreviewCache::default()),
            in_flight: Mutex::new(HashMap::new()),
            permits: Arc::new(Permits::new(2)),
            options: Mutex::new(PreviewOptions::from_settings(&crate::settings::AppSettings::default())),
            archive: ArchivePreview::new(),
            shell,
            resolver,
        })
    }

    pub fn set_options(&self, options: PreviewOptions) {
        *self.options.lock().unwrap_or_else(|err| err.into_inner()) = options;
        self.cache.lock().unwrap_or_else(|err| err.into_inner()).clear();
    }

    pub fn options(&self) -> PreviewOptions {
        self.options.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    pub fn select_provider(path: &str) -> bool {
        provider_for(path).is_some()
    }

    pub fn start(self: &Arc<Self>, x: i32, y: i32) -> PreviewSession {
        let options = self.options();
        let dpi = crate::win::dpi::dpi_scale_at(x, y);
        let path_slot = Arc::new(Slot::new());
        let quick_slot = Arc::new(Slot::new());
        let full_slot = Arc::new(Slot::new());
        let session = PreviewSession {
            x,
            y,
            dpi_scale: dpi,
            path: path_slot.clone(),
            quick: quick_slot.clone(),
            full: full_slot.clone(),
        };
        let this = Arc::clone(self);
        thread::spawn(move || {
            let path = (this.resolver)(x, y);
            path_slot.set(path.clone());
            let Some(path) = path else {
                quick_slot.set(None);
                full_slot.set(None);
                return;
            };
            let request = build_request(&path, &options, dpi);
            let show_quick = options.show_quick_thumbnail
                && ImagePreview::can_handle(&path)
                && !path.to_ascii_lowercase().ends_with(".gif")
                && !this.cached(&request);
            if show_quick {
                let quick_slot = quick_slot.clone();
                let shell = Arc::clone(&this.shell);
                let request = request.clone();
                let path = path.clone();
                thread::spawn(move || {
                    let thumb = shell.get(&path, request.max_image_pixels, true);
                    quick_slot.set(thumb.map(|image| PreviewResult {
                        kind: PreviewKind::Image,
                        image_width: image.width,
                        image_height: image.height,
                        is_placeholder: true,
                        source_path: Some(path),
                        image: Some(image),
                        ..PreviewResult::empty()
                    }));
                });
            } else {
                quick_slot.set(None);
            }
            let mut result = this.generate(&request);
            if result.kind == PreviewKind::Video && result.image.is_none() {
                result.image = this.shell.get(&path, request.max_image_pixels, true);
            }
            full_slot.set(Some(result));
        });
        session
    }

    pub fn preview_path(self: &Arc<Self>, path: &str, dpi_scale: f64) -> PreviewResult {
        if provider_for(path).is_none() {
            return PreviewResult::unsupported(path);
        }
        let request = build_request(path, &self.options(), dpi_scale);
        self.generate(&request)
    }

    pub fn preview_archive_entry(&self, archive_path: &str, entry_path: &str, dpi_scale: f64) -> PreviewResult {
        let template = build_request(archive_path, &self.options(), dpi_scale);
        self.archive.preview_entry(archive_path, entry_path, &template)
    }

    fn cached(&self, request: &PreviewRequest) -> bool {
        let Some(key) = PreviewCache::key_for(request) else { return false };
        self.cache.lock().unwrap_or_else(|err| err.into_inner()).get(&key).is_some()
    }

    fn generate(self: &Arc<Self>, request: &PreviewRequest) -> PreviewResult {
        let Some(key) = PreviewCache::key_for(request) else {
            return PreviewResult::from_error(
                &request.path,
                i18n::tf("FileNotFound", &[&request.path]),
                String::new(),
            );
        };
        if let Some(hit) = self.cache.lock().unwrap_or_else(|err| err.into_inner()).get(&key) {
            return hit;
        }
        let slot = {
            let mut map = self.in_flight.lock().unwrap_or_else(|err| err.into_inner());
            if let Some(existing) = map.get(&key) {
                existing.clone()
            } else {
                let slot = Arc::new(Slot::new());
                map.insert(key.clone(), slot.clone());
                drop(map);
                let slot2 = slot.clone();
                let this = Arc::clone(self);
                let request = request.clone();
                let key2 = key.clone();
                thread::spawn(move || {
                    this.permits.acquire();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        dispatch(&request, &this.archive, this.shell.as_ref())
                    }))
                    .unwrap_or_else(|_| {
                        PreviewResult::from_error(&request.path, i18n::t("PreviewFailedTitle"), "decode panicked".to_string())
                    });
                    if !matches!(result.kind, PreviewKind::Error) && !result.is_placeholder {
                        if let Some(cache_key) = PreviewCache::key_for(&request) {
                            this.cache
                                .lock()
                                .unwrap_or_else(|err| err.into_inner())
                                .insert(cache_key, result.clone());
                        }
                    }
                    this.in_flight.lock().unwrap_or_else(|err| err.into_inner()).remove(&key2);
                    slot2.set(result);
                    this.permits.release();
                });
                slot
            }
        };
        slot.wait()
    }
}

fn dispatch(request: &PreviewRequest, archive: &ArchivePreview, shell: &dyn ThumbnailSource) -> PreviewResult {
    if ArchivePreview::can_handle(&request.path) {
        archive.generate(request)
    } else if SvgPreview::can_handle(&request.path) {
        SvgPreview::generate(request)
    } else if ImagePreview::can_handle(&request.path) {
        ImagePreview::generate(request, Some(shell))
    } else if VideoPreview::can_handle(&request.path) {
        VideoPreview::generate(request)
    } else if TextPreview::can_handle(&request.path) {
        TextPreview::generate(request)
    } else if FolderPreview::can_handle(&request.path) {
        FolderPreview::generate(request)
    } else {
        PreviewResult::unsupported(&request.path)
    }
}

pub fn provider_for(path: &str) -> Option<&'static str> {
    if ArchivePreview::can_handle(path) {
        Some("archive")
    } else if SvgPreview::can_handle(path) {
        Some("svg")
    } else if ImagePreview::can_handle(path) {
        Some("image")
    } else if VideoPreview::can_handle(path) {
        Some("video")
    } else if TextPreview::can_handle(path) {
        Some("text")
    } else if Path::new(path).is_dir() {
        Some("folder")
    } else {
        None
    }
}

fn build_request(path: &str, options: &PreviewOptions, dpi_scale: f64) -> PreviewRequest {
    PreviewRequest {
        path: path.to_string(),
        max_image_pixels: to_physical_pixels(options.max_image_logical_pixels, dpi_scale),
        dpi_scale,
        animate_gif: options.animate_gif,
        text_max_bytes: options.text_max_bytes,
        text_max_lines: options.text_max_lines,
        render_markdown: options.render_markdown,
    }
}
