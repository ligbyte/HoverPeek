use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, RichText, TextureHandle, TextureOptions, ViewportBuilder, ViewportId};

use crate::i18n;
use crate::imaging::{self, DecodedImage};
use crate::logutil;
use crate::placement::{self, PixelRect};
use crate::preview::{PreviewKind, PreviewOptions, PreviewPipeline, PreviewResult, PreviewSession};
use crate::settings::{AppSettings, Limits, SettingsService};
use crate::textutil;
use crate::win::{self, hook::MouseHook, resolver::ExplorerResolver, thumb::ShellThumbnails, video::{VideoFrame, VideoPlayer}};

use super::highlight;
use super::markdown;
use super::theme::{self, Palette};

/// Painted title-bar height for text, folder, and archive previews.
/// Two tight lines (name, then encoding/size) plus a hairline.
const HEADER_H: f32 = 46.0;
const MIN_W: f32 = 320.0;
const MIN_H: f32 = 120.0;
/// Half of each side, so the preview covers one quarter of the previous area.
const WINDOW_SCALE: f32 = 0.5;
const IMAGE_TEXTURE: usize = usize::MAX - 1;
const VIDEO_TEXTURE: usize = usize::MAX;
const APP_ICON: &str = r"F:\app_icon.ico";
/// Distinct from the hidden root window. Both used to be titled "Peek", so
/// positioning the preview resized and raised the root window instead.
const PREVIEW_TITLE: &str = "HoverPeek Preview";

static PONG_MS: AtomicU64 = AtomicU64::new(0);

pub fn run(service: &mut SettingsService) -> Result<(), String> {
    start_watchdog();
    win::video::warm_up();
    let settings = service.current();
    win::hook::publish_settings(settings.hover_delay_ms as u64, settings.jitter_tolerance_px);
    let hook = MouseHook::start(settings.hover_delay_ms as u64, settings.jitter_tolerance_px).map_err(|err| {
        i18n::tf("MouseHookFailed", &[&err])
    })?;
    let resolver = Arc::new(ExplorerResolver::new());
    let shell = ShellThumbnails::new();
    let pipeline = PreviewPipeline::new(
        shell,
        {
            let resolver = Arc::clone(&resolver);
            Arc::new(move |x, y| crate::win::resolver::resolve_at(&resolver, x, y))
        },
    );
    pipeline.set_options(PreviewOptions::from_settings(&settings));

    let mut options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([8.0, 8.0])
            .with_visible(false)
            .with_decorations(false)
            .with_taskbar(false)
            .with_active(false)
            .with_app_id("Peek"),
        persist_window: false,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    options.system_font_fallback = true;
    if let Some(icon) = load_window_icon() {
        options.viewport = options.viewport.with_icon(std::sync::Arc::new(icon));
    }

    let app = PeekApp {
        service_path: service.path().to_path_buf(),
        settings,
        pipeline,
        resolver,
        hook,
        session: None,
        hover_active: false,
        phase: Phase::Idle,
        preview: PreviewUi::default(),
        settings_open: false,
        settings_pos: None,
        draft: None,
        paused: false,
        dark: win::theme::system_is_dark(),
        theme_checked: Instant::now(),
        close_at: None,
        close_rx: None,
        inner_rx: None,
        gif_rx: None,
        textures: HashMap::new(),
        tray: None,
        video: None,
    };
    eframe::run_native(
        "HoverPeek",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx, app.dark);
            Ok(Box::new(app))
        }),
    )
    .map_err(|err| err.to_string())
}

struct PeekApp {
    service_path: std::path::PathBuf,
    settings: AppSettings,
    pipeline: Arc<PreviewPipeline>,
    resolver: Arc<ExplorerResolver>,
    hook: MouseHook,
    session: Option<PreviewSession>,
    hover_active: bool,
    phase: Phase,
    preview: PreviewUi,
    settings_open: bool,
    settings_pos: Option<egui::Pos2>,
    draft: Option<Draft>,
    paused: bool,
    dark: bool,
    theme_checked: Instant,
    close_at: Option<Instant>,
    close_rx: Option<Receiver<CloseProbe>>,
    inner_rx: Option<Receiver<InnerImage>>,
    gif_rx: Option<Receiver<Vec<imaging::GifFrame>>>,
    textures: HashMap<usize, TextureHandle>,
    tray: Option<Tray>,
    video: Option<VideoPlayer>,
}

enum Phase {
    Idle,
    Waiting { since: Instant, showed_quick: bool },
}

struct CloseProbe {
    path: Option<String>,
    previewable: bool,
}

struct InnerImage {
    key: String,
    result: PreviewResult,
}

#[derive(Default)]
struct PreviewUi {
    visible: bool,
    anchor: (i32, i32, f64),
    content: Option<PreviewResult>,
    loading_path: Option<String>,
    fade_start: Option<Instant>,
    history: Vec<String>,
    list_expanded: bool,
    inner: Option<PreviewResult>,
    inner_key: Option<String>,
    hover_key: Option<String>,
    hover_since: Option<Instant>,
    details: bool,
    rect: Option<PixelRect>,
    gif: Vec<imaging::GifFrame>,
    gif_index: usize,
    gif_next: Option<Instant>,
    logical: (f32, f32),
    /// Extra height above the content. Image and video previews have none.
    chrome: f32,
    /// Pixel size of the video frame the window was fitted to.
    media_w: u32,
    media_h: u32,
    media_locked: bool,
    video_seq: u64,
    /// `DecodedImage::id` last uploaded into `IMAGE_TEXTURE`.
    image_stamp: u64,
    lines: Vec<egui::text::LayoutJob>,
}

struct Draft {
    section: usize,
    hover: String,
    jitter: String,
    auto_close: String,
    width: String,
    height: String,
    center: bool,
    fade: String,
    image_max: String,
    gif: bool,
    quick: bool,
    text_mb: String,
    text_lines: String,
    font_size: String,
    font_family: String,
    markdown: bool,
    syntax: bool,
    video_auto: bool,
    video_muted: bool,
    archive_expand: bool,
    startup: bool,
    language: String,
    error: String,
}

struct Tray {
    icon: tray_icon::TrayIcon,
    pause: tray_icon::menu::MenuItem,
}

impl eframe::App for PeekApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        PONG_MS.store(now_ms(), Ordering::Relaxed);
        // The root window is a tiny host for the event loop. It must not take
        // mouse hits, or the file under the cursor resolves to this app.
        ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(true));
        self.ensure_tray(ctx);
        self.poll_theme(ctx);
        self.poll_hover();
        self.poll_preview();
        self.poll_close();
        self.poll_inner();
        self.advance_gif();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_after(Duration::from_millis(if self.preview.visible || self.settings_open { 16 } else { 32 }));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.preview.visible {
            self.show_preview(&ctx);
        }
        if self.settings_open {
            self.show_settings(&ctx);
        }
    }
}

impl PeekApp {
    fn ensure_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_some() {
            self.poll_tray(ctx);
            return;
        }
        match build_tray(&self.settings, self.paused) {
            Ok(tray) => {
                self.tray = Some(tray);
                self.poll_tray(ctx);
            }
            Err(err) => logutil::warn(&format!("tray icon failed: {err}")),
        }
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        use tray_icon::TrayIconEvent;
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                self.open_settings();
            }
        }
        let menu_rx = tray_icon::menu::MenuEvent::receiver();
        while let Ok(event) = menu_rx.try_recv() {
            match event.id.0.as_str() {
                "pause" => self.toggle_pause(),
                "settings" => self.open_settings(),
                "logs" => open_path(&logutil::log_directory()),
                "exit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
        }
    }

    fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.hook.set_paused(self.paused);
        if self.paused {
            self.session = None;
            self.hover_active = false;
            self.hide_preview();
        }
        if let Some(tray) = &self.tray {
            sync_tray(tray, self.paused);
        }
        logutil::info(if self.paused { "previews paused" } else { "previews resumed" });
    }

    fn open_settings(&mut self) {
        if self.draft.is_none() {
            self.draft = Some(Draft::from_settings(&self.settings));
        }
        if !self.settings_open {
            self.settings_pos = Some(centered_window(960.0, 640.0));
        }
        self.settings_open = true;
    }

    fn poll_theme(&mut self, ctx: &egui::Context) {
        if self.theme_checked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.theme_checked = Instant::now();
        let dark = win::theme::system_is_dark();
        if dark != self.dark {
            self.dark = dark;
            theme::apply(ctx, dark);
            self.preview.lines.clear();
        }
    }

    fn poll_hover(&mut self) {
        while let Some(event) = self.hook.try_recv() {
            use crate::hover::HoverEvent;
            match event {
                HoverEvent::Settled { x, y } => {
                    if self.paused || self.cursor_in_preview() {
                        continue;
                    }
                    self.session = Some(self.pipeline.start(x, y));
                }
                HoverEvent::HoverStarted { x, y } => {
                    if self.paused || self.cursor_in_preview() {
                        continue;
                    }
                    self.hover_active = true;
                    self.close_at = None;
                    let same = self.session.as_ref().is_some_and(|s| s.x == x && s.y == y);
                    if !same {
                        self.session = Some(self.pipeline.start(x, y));
                    }
                    self.phase = Phase::Waiting { since: Instant::now(), showed_quick: false };
                }
                HoverEvent::HoverEnded => {
                    self.hover_active = false;
                    if self.preview.visible {
                        self.close_at = Some(Instant::now() + Duration::from_millis(self.settings.auto_close_delay_ms.max(0) as u64));
                    }
                }
            }
        }
    }

    fn poll_preview(&mut self) {
        if self.paused {
            return;
        }
        let Phase::Waiting { since, showed_quick } = self.phase else { return };
        if !self.hover_active && !self.preview.visible {
            self.phase = Phase::Idle;
            return;
        }
        let Some(session) = &self.session else { return };
        let anchor = (session.x, session.y, session.dpi_scale);
        if let Some(path) = session.path_now().flatten() {
            if self.showing_complete(&path) {
                self.phase = Phase::Idle;
                return;
            }
        }
        if let Some(full) = session.full_now() {
            self.phase = Phase::Idle;
            match full {
                Some(result) => self.show_result(result, anchor, true),
                None => {
                    if self.preview.visible {
                        self.hide_preview();
                    }
                }
            }
            return;
        }
        if since.elapsed() >= Duration::from_millis(25) {
            if !showed_quick {
                if let Some(Some(quick)) = session.quick_now() {
                    self.show_result(quick, anchor, !self.preview.visible);
                    if let Phase::Waiting { showed_quick, .. } = &mut self.phase {
                        *showed_quick = true;
                    }
                } else if since.elapsed() >= Duration::from_millis(85) {
                    if let Some(Some(path)) = session.path_now() {
                        self.show_loading(&path, anchor);
                    }
                }
            }
        }
    }

    fn showing_complete(&self, path: &str) -> bool {
        self.preview.visible
            && self.preview.loading_path.is_none()
            && self.preview.content.as_ref().is_some_and(|c| {
                !c.is_placeholder && c.source_path.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(path))
            })
    }

    fn show_loading(&mut self, path: &str, anchor: (i32, i32, f64)) {
        self.stop_media();
        self.preview.visible = true;
        self.preview.anchor = anchor;
        self.preview.loading_path = Some(path.to_string());
        self.preview.content = None;
        self.preview.history.clear();
        self.preview.fade_start = Some(Instant::now());
        self.preview.chrome = HEADER_H;
        self.preview.media_locked = false;
        self.preview.logical = scaled_content(440.0, 220.0);
        self.place_preview();
    }

    fn show_result(&mut self, result: PreviewResult, anchor: (i32, i32, f64), fade: bool) {
        let upgrade = self.preview.visible
            && self.preview.content.as_ref().is_some_and(|c| c.is_placeholder)
            && result.kind == PreviewKind::Image
            && result.source_path.as_ref().zip(self.preview.content.as_ref().and_then(|c| c.source_path.as_ref())).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        if !upgrade {
            self.stop_media();
            self.preview.history.clear();
            self.preview.details = false;
            self.preview.inner = None;
            self.preview.inner_key = None;
            self.preview.lines.clear();
            self.preview.gif.clear();
            self.preview.media_locked = false;
            self.preview.media_w = 0;
            self.preview.media_h = 0;
            self.preview.video_seq = 0;
            self.textures.remove(&VIDEO_TEXTURE);
        }
        self.preview.visible = true;
        self.preview.anchor = anchor;
        self.preview.loading_path = None;
        self.preview.list_expanded = result.kind != PreviewKind::Archive || self.settings.archive_auto_expand;
        if result.kind == PreviewKind::Text {
            self.rebuild_lines(&result);
        }
        if result.kind == PreviewKind::Video && self.settings.video_auto_play {
            if let Some(path) = result.video_path.clone() {
                self.video = Some(VideoPlayer::spawn(path, self.settings.video_muted));
            }
        }
        if let Some(bytes) = result.gif_bytes.clone().filter(|_| self.settings.enable_gif_animation) {
            let max_px = result.image.as_ref().map(|i| i.width.max(i.height)).unwrap_or(self.settings.image_max_dimension as u32);
            let (tx, rx) = mpsc::channel();
            self.inner_rx = None;
            thread::spawn(move || {
                if let Ok(frames) = imaging::decode_gif(&bytes, max_px.max(1)) {
                    let _ = tx.send(frames);
                }
            });
            self.preview.gif.clear();
            self.gif_rx = Some(rx);
        }
        self.preview.content = Some(result);
        if fade && !upgrade {
            self.preview.fade_start = Some(Instant::now());
        }
        self.layout_preview();
        self.place_preview();
    }

    fn rebuild_lines(&mut self, result: &PreviewResult) {
        let Some(text) = result.text.as_deref() else { return };
        let ext = result.file_extension.as_deref().unwrap_or("");
        let palette = if self.dark { Palette::dark() } else { Palette::light() };
        self.preview.lines = highlight::layout_lines(
            text,
            ext,
            self.settings.text_font_size as f32,
            self.settings.enable_syntax_highlighting && !result.is_markdown,
            palette,
        );
    }

    fn layout_preview(&mut self) {
        let max_w = self.settings.window_width as f32;
        let max_h = (self.settings.window_height as f32 - HEADER_H).max(MIN_H);
        let tight = self.preview.content.as_ref().is_some_and(|result| {
            matches!(result.kind, PreviewKind::Image | PreviewKind::Video)
        });
        if tight {
            let (px_w, px_h) = if self.preview.media_locked {
                (self.preview.media_w, self.preview.media_h)
            } else if let Some(image) = self.preview.content.as_ref().and_then(|result| result.image.as_ref()) {
                (image.width, image.height)
            } else {
                let result = self.preview.content.as_ref();
                (result.map(|r| r.image_width).unwrap_or(0), result.map(|r| r.image_height).unwrap_or(0))
            };
            let dpi = self.preview.anchor.2.max(0.01) as f32;
            let work = win::dpi::work_area_at(self.preview.anchor.0, self.preview.anchor.1);
            let cap_w = (max_w * WINDOW_SCALE).min(work.width() as f32 / dpi).max(1.0);
            let cap_h = (self.settings.window_height as f32 * WINDOW_SCALE).min(work.height() as f32 / dpi).max(1.0);
            let size = if px_w > 0 && px_h > 0 {
                fit(px_w as f32 / dpi, px_h as f32 / dpi, cap_w, cap_h)
            } else {
                let w = cap_w.max(160.0);
                (w, w * 9.0 / 16.0)
            };
            self.preview.logical = (size.0.max(1.0), size.1.max(1.0));
            self.preview.chrome = 0.0;
            return;
        }
        let size = match &self.preview.content {
            Some(result) => match result.kind {
                PreviewKind::Folder | PreviewKind::Archive => {
                    let count = result.entries.as_ref().map(|e| e.len()).unwrap_or(0);
                    let has_image = result.entries.as_ref().is_some_and(|e| e.iter().any(|e| e.is_image));
                    if !self.preview.list_expanded {
                        (max_w, MIN_H)
                    } else if has_image {
                        (max_w, max_h)
                    } else {
                        let h = 30.0 + (count.max(3) as f32) * 26.0 + 16.0;
                        (max_w, h.min(max_h).max(MIN_H))
                    }
                }
                _ => (max_w, max_h),
            },
            None => (440.0, 180.0),
        };
        self.preview.logical = scaled_content(size.0, size.1);
        self.preview.chrome = HEADER_H;
    }

    fn place_preview(&mut self) {
        let (x, y, scale) = self.preview.anchor;
        let (w, h) = self.preview.logical;
        let work = win::dpi::work_area_at(x, y);
        let rect = placement::compute(
            x,
            y,
            (w as f64 * scale).ceil() as i32,
            ((h + self.preview.chrome) as f64 * scale).ceil() as i32,
            work,
            self.settings.center_window,
            scale,
        );
        self.preview.rect = Some(rect);
    }

    fn hide_preview(&mut self) {
        self.stop_media();
        self.preview = PreviewUi::default();
        self.phase = Phase::Idle;
        self.close_at = None;
        self.close_rx = None;
    }

    fn stop_media(&mut self) {
        if let Some(video) = self.video.take() {
            video.stop();
        }
        self.preview.gif.clear();
        self.gif_rx = None;
        self.textures.remove(&VIDEO_TEXTURE);
        self.preview.video_seq = 0;
    }

    fn cursor_in_preview(&self) -> bool {
        let Some(rect) = self.preview.rect else { return false };
        if !self.preview.visible {
            return false;
        }
        let (x, y) = win::dpi::cursor_pos();
        rect.contains(x, y)
    }

    fn poll_close(&mut self) {
        if let Some(rx) = &self.close_rx {
            if let Ok(probe) = rx.try_recv() {
                self.close_rx = None;
                let shown = self.preview.content.as_ref().and_then(|c| c.source_path.clone());
                if probe.path.as_ref().zip(shown.as_ref()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) {
                    self.close_at = None;
                    return;
                }
                if probe.previewable {
                    self.close_at = Some(Instant::now() + Duration::from_millis(250));
                    return;
                }
                self.hide_preview();
                return;
            }
        }
        let Some(deadline) = self.close_at else { return };
        if Instant::now() < deadline {
            return;
        }
        if self.cursor_in_preview() {
            self.close_at = Some(Instant::now() + Duration::from_millis(250));
            return;
        }
        if self.close_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.close_rx = Some(rx);
        let resolver = Arc::clone(&self.resolver);
        thread::spawn(move || {
            let (x, y) = win::dpi::cursor_pos();
            let under = crate::win::resolver::resolve_at(&resolver, x, y);
            let previewable = under.as_deref().is_some_and(PreviewPipeline::select_provider);
            let _ = tx.send(CloseProbe { path: under, previewable });
        });
    }

    fn poll_inner(&mut self) {
        if let Some(rx) = &self.inner_rx {
            if let Ok(inner) = rx.try_recv() {
                if self.preview.hover_key.as_deref() == Some(inner.key.as_str()) {
                    self.preview.inner_key = Some(inner.key);
                    self.preview.inner = Some(inner.result);
                }
                self.inner_rx = None;
            }
        }
        let Some(key) = self.preview.hover_key.clone() else { return };
        let Some(since) = self.preview.hover_since else { return };
        if since.elapsed() < Duration::from_millis(80) || self.preview.inner_key.as_deref() == Some(&key) || self.inner_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.inner_rx = Some(rx);
        let pipeline = Arc::clone(&self.pipeline);
        let archive = self.preview.content.as_ref().and_then(|c| c.source_path.clone());
        let kind = self.preview.content.as_ref().map(|c| c.kind);
        let dpi = self.preview.anchor.2;
        let key2 = key.clone();
        thread::spawn(move || {
            let result = if kind == Some(PreviewKind::Archive) {
                archive.map(|archive| pipeline.preview_archive_entry(&archive, &key2, dpi)).unwrap_or_else(|| PreviewResult::unsupported(&key2))
            } else {
                pipeline.preview_path(&key2, dpi)
            };
            let _ = tx.send(InnerImage { key: key2, result });
        });
    }

    fn advance_gif(&mut self) {
        if let Some(rx) = &self.gif_rx {
            if let Ok(frames) = rx.try_recv() {
                let delay = frames.first().map(|frame| frame.delay_ms.max(20)).unwrap_or(100);
                self.preview.gif = frames;
                self.preview.gif_index = 0;
                self.preview.gif_next = Some(Instant::now() + Duration::from_millis(delay as u64));
                self.gif_rx = None;
            }
        }
        if self.preview.gif.is_empty() {
            return;
        }
        let now = Instant::now();
        if self.preview.gif_next.is_some_and(|t| now < t) {
            return;
        }
        self.preview.gif_index = (self.preview.gif_index + 1) % self.preview.gif.len();
        let delay = self.preview.gif[self.preview.gif_index].delay_ms.max(20);
        self.preview.gif_next = Some(now + Duration::from_millis(delay as u64));
    }

    fn note_video_size(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || self.preview.media_locked {
            return;
        }
        if !self.preview.content.as_ref().is_some_and(|c| c.kind == PreviewKind::Video) {
            return;
        }
        self.preview.media_w = width;
        self.preview.media_h = height;
        self.preview.media_locked = true;
        self.layout_preview();
        self.place_preview();
    }

    fn show_preview(&mut self, ctx: &egui::Context) {
        let video_frame = self.video.as_ref().and_then(|v| v.latest());
        if let Some(frame) = &video_frame {
            self.note_video_size(frame.image.width, frame.image.height);
        }
        let rect = self.preview.rect.unwrap_or(PixelRect::new(100, 100, 900, 700));
        let scale = self.preview.anchor.2.max(0.01) as f32;
        let builder = ViewportBuilder::default()
            .with_title(PREVIEW_TITLE)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_inner_size([self.preview.logical.0, self.preview.logical.1 + self.preview.chrome])
            .with_position(egui::pos2(rect.left as f32 / scale, rect.top as f32 / scale));
        let mut actions = PreviewActions::default();
        let fade = fade_alpha(self.preview.fade_start, self.settings.fade_in_duration_ms);
        let dark = false;
        let font_size = self.settings.text_font_size as f32;
        let content = self.preview.content.clone();
        let loading = self.preview.loading_path.clone();
        let expanded = self.preview.list_expanded;
        let history = !self.preview.history.is_empty();
        let lines = self.preview.lines.clone();
        let details = self.preview.details;
        let inner = self.preview.inner.clone();
        let gif = self.preview.gif.get(self.preview.gif_index).map(|f| f.image.clone());
        let video_error = self.video.as_ref().and_then(|v| v.error());
        self.textures.retain(|key, _| *key == IMAGE_TEXTURE || *key == VIDEO_TEXTURE);
        let mut textures = std::mem::take(&mut self.textures);
        let mut uploaded = self.preview.video_seq;
        let mut image_stamp = self.preview.image_stamp;
        ctx.show_viewport_immediate(ViewportId::from_hash_of("peek-preview"), builder, |ui, _| {
            theme::apply(ui.ctx(), dark);
            let palette = theme::palette(ui);
            // Cover the previous frame before the fade, so a new GIF does not
            // composite over the last image or video.
            ui.painter().rect_filled(ui.max_rect(), 0.0, palette.surface);
            ui.set_opacity(fade);
            actions = draw_preview(ui, &palette, dark, font_size, content.as_ref(), loading.as_deref(), expanded, history, &lines, details, inner.as_ref(), gif.as_ref(), video_frame.as_ref(), video_error.as_deref(), &mut textures, &mut uploaded, &mut image_stamp);
        });
        self.preview.video_seq = uploaded;
        self.preview.image_stamp = image_stamp;
        self.textures = textures;
        self.apply_preview_actions(actions);
        if let Some(rect) = self.preview.rect {
            nudge_preview(rect);
        }
    }

    fn apply_preview_actions(&mut self, actions: PreviewActions) {
        if actions.back {
            if let Some(path) = self.preview.history.pop() {
                let result = self.pipeline.preview_path(&path, self.preview.anchor.2);
                self.preview.media_locked = false;
                self.preview.media_w = 0;
                self.preview.media_h = 0;
                self.preview.content = Some(result);
                self.preview.loading_path = None;
                self.layout_preview();
            }
        }
        if actions.toggle_expand {
            self.preview.list_expanded = !self.preview.list_expanded;
            self.layout_preview();
            self.place_preview();
        }
        if actions.details {
            self.preview.details = true;
        }
        if actions.play {
            if let Some(path) = self.preview.content.as_ref().and_then(|c| c.video_path.clone()) {
                self.video = Some(VideoPlayer::spawn(path, self.settings.video_muted));
            }
        }
        if let Some(path) = actions.open {
            if let Some(current) = self.preview.content.as_ref().and_then(|c| c.source_path.clone()) {
                self.preview.history.push(current);
            }
            let result = if self.preview.content.as_ref().is_some_and(|c| c.kind == PreviewKind::Archive) {
                let archive = self.preview.history.last().cloned().unwrap_or_default();
                self.pipeline.preview_archive_entry(&archive, &path, self.preview.anchor.2)
            } else {
                self.pipeline.preview_path(&path, self.preview.anchor.2)
            };
            if result.kind == PreviewKind::Text {
                self.rebuild_lines(&result);
            }
            self.preview.media_locked = false;
            self.preview.media_w = 0;
            self.preview.media_h = 0;
            self.preview.content = Some(result);
            self.preview.loading_path = None;
            self.preview.inner = None;
            self.layout_preview();
        }
        match actions.hover {
            HoverChange::Unchanged => {}
            HoverChange::Left => {
                self.preview.hover_key = None;
                self.preview.hover_since = None;
            }
            HoverChange::Entered(key) => {
                if self.preview.hover_key.as_deref() != Some(&key) {
                    self.preview.hover_key = Some(key);
                    self.preview.hover_since = Some(Instant::now());
                }
            }
        }
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.draft.as_mut() else { self.settings_open = false; return };
        let mut close = false;
        let mut saved = None;
        let path = self.service_path.clone();
        let mut builder = ViewportBuilder::default()
            .with_title(i18n::t("SettingsWindowTitle"))
            .with_inner_size([960.0, 640.0])
            .with_min_inner_size([860.0, 560.0])
            .with_active(true);
        if let Some(pos) = self.settings_pos.take() {
            builder = builder.with_position(pos);
        }
        ctx.show_viewport_immediate(ViewportId::from_hash_of("peek-settings"), builder, |ui, _| {
            theme::apply(ui.ctx(), false);
            if ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }
            saved = draw_settings(ui, draft, &path);
        });
        if let Some(action) = saved {
            match action {
                SettingsAction::Save(settings) => {
                    let language_changed = settings.language != self.settings.language;
                    match save_settings(&self.service_path, &settings) {
                        Ok(saved) => {
                            win::startup::set_run_at_startup(saved.start_with_windows);
                            win::hook::publish_settings(saved.hover_delay_ms as u64, saved.jitter_tolerance_px);
                            self.pipeline.set_options(PreviewOptions::from_settings(&saved));
                            self.settings = saved;
                            if language_changed {
                                win::msg::info(&i18n::t("TrayRunningTitle"), &i18n::t("SaveSuccessLanguageChanged"));
                            }
                            close = true;
                        }
                        Err(err) => {
                            if let Some(draft) = &mut self.draft {
                                draft.error = err;
                            }
                        }
                    }
                }
                SettingsAction::Cancel => close = true,
            }
        }
        if close {
            self.settings_open = false;
            self.draft = None;
        }
        let _ = ui_cancel_clicked;
    }
}

fn ui_cancel_clicked() -> bool { false }

#[derive(Default)]
struct PreviewActions {
    back: bool,
    toggle_expand: bool,
    details: bool,
    play: bool,
    open: Option<String>,
    hover: HoverChange,
}

enum HoverChange {
    Unchanged,
    Left,
    Entered(String),
}

impl Default for HoverChange {
    fn default() -> Self { Self::Unchanged }
}

enum SettingsAction {
    Save(AppSettings),
    Cancel,
}

fn draw_preview(
    ui: &mut egui::Ui,
    palette: &Palette,
    dark: bool,
    font_size: f32,
    content: Option<&PreviewResult>,
    loading: Option<&str>,
    expanded: bool,
    history: bool,
    lines: &[egui::text::LayoutJob],
    details: bool,
    inner: Option<&PreviewResult>,
    gif: Option<&DecodedImage>,
    video: Option<&VideoFrame>,
    video_error: Option<&str>,
    textures: &mut HashMap<usize, TextureHandle>,
    uploaded: &mut u64,
    image_stamp: &mut u64,
) -> PreviewActions {
    let mut actions = PreviewActions::default();
    let tight = content.is_some_and(|c| matches!(c.kind, PreviewKind::Image | PreviewKind::Video));
    ui.painter().rect_filled(ui.max_rect(), 0.0, palette.surface);
    if !tight {
        draw_header(ui, palette, content, loading, expanded, history, &mut actions);
    }
    if let Some(path) = loading {
        message(ui, palette, &i18n::t("PreviewLoading"), path, None, false, &mut actions);
        return actions;
    }
    let Some(content) = content else { return actions };
    match content.kind {
        PreviewKind::Image => {
            let image = gif.or(content.image.as_ref());
            if let Some(image) = image {
                show_image(ui, image, textures, image_stamp, true);
            }
        }
        PreviewKind::Folder | PreviewKind::Archive if expanded => {
            ui.columns(if inner.and_then(|i| i.image.as_ref()).is_some() { 2 } else { 1 }, |cols| {
                if let Some(entries) = &content.entries {
                    egui::ScrollArea::vertical().id_salt("file-list").show(&mut cols[0], |ui| {
                        egui::Grid::new("files").striped(true).show(ui, |ui| {
                            ui.label(RichText::new(i18n::t("HeaderName")).strong());
                            ui.label(RichText::new(i18n::t("HeaderSize")).strong());
                            ui.label(RichText::new(i18n::t("HeaderModified")).strong());
                            ui.end_row();
                            let mut hovered = None;
                            for entry in entries.iter() {
                                let label = format!("{} {}", if entry.is_directory { "[DIR]" } else if entry.is_image { "[IMG]" } else { "[FILE]" }, entry.name);
                                let response = ui.add(egui::Label::new(label).sense(egui::Sense::click()));
                                if response.double_clicked() {
                                    actions.open = Some(entry.full_path.clone());
                                }
                                if response.hovered() && entry.is_image {
                                    hovered = Some(entry.full_path.clone());
                                }
                                ui.label(if entry.is_directory { String::new() } else { textutil::format_size(entry.size) });
                                ui.label(&entry.modified);
                                ui.end_row();
                            }
                            actions.hover = match hovered {
                                Some(key) => HoverChange::Entered(key),
                                None => HoverChange::Left,
                            };
                        });
                    });
                }
                if cols.len() == 2 {
                    if let Some(image) = inner.and_then(|r| r.image.as_ref()) {
                        show_image(&mut cols[1], image, textures, image_stamp, false);
                    }
                }
            });
        }
        PreviewKind::Video => {
            if let Some(err) = video_error {
                message(ui, palette, &i18n::t("VideoCannotPlay"), err, None, false, &mut actions);
            } else if let Some(frame) = video {
                show_video_frame(ui, frame, textures, uploaded);
            } else if let Some(poster) = &content.image {
                let response = show_image(ui, poster, textures, image_stamp, true);
                if response.clicked() {
                    actions.play = true;
                }
            } else if ui.button(i18n::t("LabelVideoAutoPlay")).clicked() {
                actions.play = true;
            }
        }
        PreviewKind::Text if content.is_markdown && content.text.is_some() => {
            egui::ScrollArea::vertical().show(ui, |ui| {
                markdown::show(ui, content.text.as_deref().unwrap_or(""), *palette, dark);
            });
        }
        PreviewKind::Text => {
            egui::ScrollArea::both().show(ui, |ui| {
                egui::Frame::new().fill(palette.code_bg).show(ui, |ui| {
                    let row = (font_size + 4.0).max(16.0);
                    egui::ScrollArea::vertical().show_rows(ui, row, lines.len(), |ui, range| {
                        for row in range {
                            if let Some(job) = lines.get(row) {
                                ui.label(job.clone());
                            }
                        }
                    });
                });
            });
        }
        PreviewKind::Error => message(ui, palette, &i18n::t("PreviewFailedTitle"), content.error_message.as_deref().unwrap_or(""), content.error_detail.as_deref(), details, &mut actions),
        _ => message(ui, palette, &i18n::t("UnsupportedFileType"), content.source_path.as_deref().unwrap_or(""), None, false, &mut actions),
    }
    actions
}

fn draw_header(
    ui: &mut egui::Ui,
    palette: &Palette,
    content: Option<&PreviewResult>,
    loading: Option<&str>,
    expanded: bool,
    history: bool,
    actions: &mut PreviewActions,
) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.spacing_mut().interact_size.y = 16.0;
            let path = content.and_then(|item| item.source_path.as_deref()).or(loading).unwrap_or("");
            let name = std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path);
            let show_badge = content.is_some_and(|item| item.is_placeholder || item.is_truncated);
            let show_archive = content.is_some_and(|item| item.kind == PreviewKind::Archive);
            ui.horizontal(|ui| {
                if history && header_button(ui, "←", palette).on_hover_text(i18n::t("FolderBack")).clicked() {
                    actions.back = true;
                }
                ui.label(RichText::new(name).size(13.5).strong().color(palette.text));
                if show_archive || show_badge {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if show_archive {
                            let label = if expanded { i18n::t("CollapseFileList") } else { i18n::t("ExpandFileList") };
                            if header_button(ui, &label, palette).clicked() {
                                actions.toggle_expand = true;
                            }
                        }
                        if content.is_some_and(|item| item.is_truncated) {
                            badge(ui, palette, &i18n::t("BadgeTruncated"));
                        }
                        if content.is_some_and(|item| item.is_placeholder) {
                            badge(ui, palette, &i18n::t("BadgeLowRes"));
                        }
                    });
                }
            });
            let meta = meta_line(content);
            if !meta.is_empty() {
                ui.label(RichText::new(meta).size(11.0).color(palette.text_tertiary));
            }
        });
    let width = ui.available_width();
    let y = ui.cursor().min.y;
    ui.painter().hline(ui.cursor().min.x..=ui.cursor().min.x + width, y, egui::Stroke::new(1.0, palette.stroke));
}

fn header_button(ui: &mut egui::Ui, text: &str, palette: &Palette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).size(12.0).color(palette.text))
            .fill(Color32::WHITE)
            .stroke(egui::Stroke::new(1.0, palette.stroke))
            .corner_radius(4)
            .min_size(egui::vec2(16.0, 18.0)),
    )
}

fn show_image(
    ui: &mut egui::Ui,
    image: &DecodedImage,
    textures: &mut HashMap<usize, TextureHandle>,
    stamp: &mut u64,
    fill: bool,
) -> egui::Response {
    let current = textures.get(&IMAGE_TEXTURE).filter(|_| *stamp == image.id).cloned();
    let handle = if let Some(handle) = current {
        handle
    } else {
        let color = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
        let handle = if let Some(handle) = textures.get_mut(&IMAGE_TEXTURE) {
            handle.set(color, TextureOptions::LINEAR);
            handle.clone()
        } else {
            let handle = ui.ctx().load_texture("peek-image", color, TextureOptions::LINEAR);
            textures.insert(IMAGE_TEXTURE, handle.clone());
            handle
        };
        *stamp = image.id;
        handle
    };
    if fill {
        paint_texture(ui, &handle)
    } else {
        ui.add(egui::Image::new(&handle).sense(egui::Sense::click()).fit_to_exact_size(ui.available_size().max(egui::vec2(32.0, 32.0))))
    }
}

fn show_video_frame(ui: &mut egui::Ui, frame: &VideoFrame, textures: &mut HashMap<usize, TextureHandle>, uploaded: &mut u64) -> egui::Response {
    let image = &frame.image;
    let color = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
    let handle = if let Some(handle) = textures.get_mut(&VIDEO_TEXTURE) {
        let [width, height] = handle.resolution();
        if width == image.width as usize && height == image.height as usize && frame.seq != *uploaded {
            handle.set(color, TextureOptions::LINEAR);
            *uploaded = frame.seq;
        }
        handle.clone()
    } else {
        let handle = ui.ctx().load_texture("peek-video", color, TextureOptions::LINEAR);
        *uploaded = frame.seq;
        textures.insert(VIDEO_TEXTURE, handle.clone());
        handle
    };
    paint_texture(ui, &handle)
}

fn paint_texture(ui: &mut egui::Ui, handle: &TextureHandle) -> egui::Response {
    let rect = ui.max_rect();
    ui.painter().image(
        handle.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.allocate_rect(rect, egui::Sense::click())
}

fn message(ui: &mut egui::Ui, palette: &Palette, title: &str, body: &str, detail: Option<&str>, details: bool, actions: &mut PreviewActions) {
    ui.vertical_centered(|ui| {
        ui.add_space(24.0);
        ui.label(RichText::new(title).strong().color(palette.text));
        if !body.is_empty() {
            ui.label(RichText::new(body).color(palette.text_secondary));
        }
        if let Some(detail) = detail {
            if !details && ui.button(i18n::t("PreviewShowDetails")).clicked() {
                actions.details = true;
            }
            if details {
                ui.label(RichText::new(detail).font(egui::FontId::monospace(11.0)).color(palette.text_secondary));
            }
        }
    });
}

fn badge(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    egui::Frame::new()
        .fill(palette.canvas)
        .stroke(egui::Stroke::new(1.0, palette.stroke))
        .corner_radius(5.0)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(palette.text_secondary));
        });
}

fn meta_line(content: Option<&PreviewResult>) -> String {
    let Some(content) = content else { return String::new() };
    match content.kind {
        PreviewKind::Image => join([
            (content.image_width > 0).then(|| format!("{} × {}", content.image_width, content.image_height)),
            content.image_format.clone(),
            (content.file_size > 0).then(|| textutil::format_size(content.file_size)),
        ]),
        PreviewKind::Folder | PreviewKind::Archive => {
            let count = content.entries.as_ref().map(|e| e.len()).unwrap_or(0);
            let items = i18n::tf("MetaItems", &[&count.to_string()]);
            if content.kind == PreviewKind::Archive {
                join([Some(items), Some(textutil::format_size(content.file_size))])
            } else {
                items
            }
        }
        PreviewKind::Video => join([
            content.video_path.as_deref().and_then(|p| std::path::Path::new(p).extension()).and_then(|e| e.to_str()).map(|e| e.to_ascii_uppercase()),
            Some(textutil::format_size(content.file_size)),
        ]),
        PreviewKind::Text => join([
            content.is_markdown.then(|| "Markdown".to_string()),
            content.text_encoding.clone(),
            Some(textutil::format_size(content.file_size)),
        ]),
        _ => String::new(),
    }
}

fn join(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn scaled_content(content_w: f32, content_h: f32) -> (f32, f32) {
    let full_w = content_w.max(MIN_W);
    let full_h = content_h.max(MIN_H) + HEADER_H;
    let window_w = (full_w * WINDOW_SCALE).max(280.0);
    let window_h = (full_h * WINDOW_SCALE).max(180.0);
    (window_w, (window_h - HEADER_H).max(72.0))
}

fn fit(w: f32, h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (max_w, max_h);
    }
    let scale = (max_w / w).min(max_h / h).min(1.0);
    (w * scale, h * scale)
}

fn fade_alpha(start: Option<Instant>, duration_ms: i32) -> f32 {
    let Some(start) = start else { return 1.0 };
    if duration_ms <= 0 {
        return 1.0;
    }
    let t = (start.elapsed().as_secs_f32() / (duration_ms as f32 / 1000.0)).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn centered_window(width: f32, height: f32) -> egui::Pos2 {
    let (x, y) = win::dpi::cursor_pos();
    let work = win::dpi::work_area_at(x, y);
    let scale = win::dpi::dpi_scale_at(x, y).max(1.0);
    let px_w = (width as f64 * scale) as i32;
    let px_h = (height as f64 * scale) as i32;
    let left = work.left + (work.width() - px_w).max(0) / 2;
    let top = work.top + (work.height() - px_h).max(0) / 2;
    egui::pos2(left as f32 / scale as f32, top as f32 / scale as f32)
}

fn draw_settings(ui: &mut egui::Ui, draft: &mut Draft, settings_path: &std::path::Path) -> Option<SettingsAction> {
    let tabs = [
        i18n::t("TabHoverBehavior"),
        i18n::t("TabPreviewWindow"),
        i18n::t("SectionImage"),
        i18n::t("SectionText"),
        i18n::t("SectionVideo"),
        i18n::t("SectionArchive"),
        i18n::t("SectionGeneral"),
        i18n::t("TabAbout"),
    ];
    let palette = theme::palette(ui);
    ui.painter().rect_filled(ui.max_rect(), 0.0, palette.surface);
    let mut action = None;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 22)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            for (index, tab) in tabs.iter().enumerate() {
                let selected = draft.section == index;
                let color = if selected { palette.text } else { palette.text_secondary };
                let mut text = RichText::new(tab.as_str()).size(15.0).color(color);
                if selected {
                    text = text.strong();
                }
                let response = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
                if response.clicked() {
                    draft.section = index;
                }
                if selected {
                    let rect = response.rect;
                    ui.painter().hline(
                        rect.left()..=rect.right(),
                        rect.bottom() + 6.0,
                        egui::Stroke::new(2.5, palette.accent),
                    );
                }
            }
        });
        ui.add_space(18.0);
        let rule = ui.cursor().min.y;
        ui.painter().hline(
            ui.cursor().min.x..=ui.cursor().min.x + ui.available_width(),
            rule,
            egui::Stroke::new(1.0, palette.stroke),
        );
        ui.add_space(18.0);
        egui::ScrollArea::vertical().max_height((ui.available_height() - 64.0).max(120.0)).show(ui, |ui| match draft.section {
                0 => {
                    field(ui, &i18n::t("LabelHoverDelay"), &i18n::t("DescHoverDelay"), &mut draft.hover, &i18n::t("UnitMilliseconds"), Limits::HOVER_DELAY_MS);
                    field(ui, &i18n::t("LabelJitterTolerance"), &i18n::t("DescJitterTolerance"), &mut draft.jitter, &i18n::t("UnitPixels"), Limits::JITTER_TOLERANCE_PX);
                    field(ui, &i18n::t("LabelAutoCloseDelay"), &i18n::t("DescAutoCloseDelay"), &mut draft.auto_close, &i18n::t("UnitMilliseconds"), Limits::AUTO_CLOSE_DELAY_MS);
                }
                1 => {
                    field(ui, &i18n::t("LabelWindowWidth"), &i18n::t("DescWindowWidth"), &mut draft.width, &i18n::t("UnitPixels"), Limits::WINDOW_WIDTH);
                    field(ui, &i18n::t("LabelWindowHeight"), &i18n::t("DescWindowHeight"), &mut draft.height, &i18n::t("UnitPixels"), Limits::WINDOW_HEIGHT);
                    toggle(ui, &i18n::t("LabelCenterWindow"), &i18n::t("DescCenterWindow"), &mut draft.center);
                    field(ui, &i18n::t("LabelFadeInDuration"), &i18n::t("DescFadeInDuration"), &mut draft.fade, &i18n::t("UnitMilliseconds"), Limits::FADE_DURATION_MS);
                }
                2 => {
                    field(ui, &i18n::t("LabelImageMaxDimension"), &i18n::t("DescImageScale"), &mut draft.image_max, &i18n::t("UnitPixels"), Limits::IMAGE_MAX_DIMENSION);
                    toggle(ui, &i18n::t("LabelEnableGifAnimation"), &i18n::t("DescGifStatic"), &mut draft.gif);
                    toggle(ui, &i18n::t("LabelShowQuickThumbnail"), &i18n::t("DescShowQuickThumbnail"), &mut draft.quick);
                }
                3 => {
                    field(ui, &i18n::t("LabelTextMaxFileSize"), &i18n::t("DescTextMaxFileSize"), &mut draft.text_mb, &i18n::t("UnitMegabytes"), Limits::TEXT_MAX_FILE_SIZE_MB);
                    field(ui, &i18n::t("LabelTextMaxLines"), &i18n::t("DescTextMaxLines"), &mut draft.text_lines, &i18n::t("UnitLines"), Limits::TEXT_MAX_LINES);
                    field(ui, &i18n::t("LabelTextFontSize"), &i18n::t("DescTextFontSize"), &mut draft.font_size, &i18n::t("UnitPoints"), Limits::TEXT_FONT_SIZE);
                    ui.label(i18n::t("LabelTextFontFamily"));
                    ui.add(egui::TextEdit::singleline(&mut draft.font_family).desired_width(220.0));
                    ui.label(RichText::new(i18n::t("DescTextFontFamily")).size(11.0).weak());
                    toggle(ui, &i18n::t("LabelEnableMarkdownRendering"), &i18n::t("DescMarkdownRendering"), &mut draft.markdown);
                    toggle(ui, &i18n::t("LabelEnableSyntaxHighlighting"), &i18n::t("DescSyntaxHighlighting"), &mut draft.syntax);
                }
                4 => {
                    toggle(ui, &i18n::t("LabelVideoAutoPlay"), &i18n::t("DescVideoThumbnail"), &mut draft.video_auto);
                    toggle(ui, &i18n::t("LabelVideoMuted"), &i18n::t("DescVideoMuted"), &mut draft.video_muted);
                }
                5 => toggle(ui, &i18n::t("LabelArchiveAutoExpand"), &i18n::t("DescArchiveAutoExpand"), &mut draft.archive_expand),
                6 => {
                    toggle(ui, &i18n::t("LabelStartWithWindows"), &i18n::t("DescStartup"), &mut draft.startup);
                    ui.label(i18n::t("LabelLanguage"));
                    egui::ComboBox::from_id_salt("language").selected_text(language_name(&draft.language)).show_ui(ui, |ui| {
                        for (code, name) in i18n::languages() {
                            ui.selectable_value(&mut draft.language, (*code).to_string(), *name);
                        }
                    });
                    ui.label(RichText::new(i18n::t("DescLanguage")).size(11.0).weak());
                }
                _ => {
                    ui.label(RichText::new(i18n::t("AboutAppName")).size(22.0).strong());
                    ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
                    ui.label(i18n::t("AboutDescription"));
                    ui.label(format!("{}  {}", i18n::t("AboutAuthorLabel"), i18n::t("AboutAuthorValue")));
                    if ui.link(i18n::t("AboutGitHubValue")).clicked() {
                        open_path_str("https://github.com/lime/HoverPeek");
                    }
                    ui.label(format!("{}  {}", i18n::t("AboutLicenseLabel"), i18n::t("AboutLicenseValue")));
                    ui.label(format!("{}  Rust", i18n::t("AboutFrameworkLabel")));
                    if ui.button(i18n::t("ButtonOpenSettingsFolder")).clicked() {
                        if let Some(dir) = settings_path.parent() {
                            open_path(dir);
                        }
                    }
                    if ui.button(i18n::t("ButtonOpenLogFolder")).clicked() {
                        open_path(&logutil::log_directory());
                    }
                }
        });
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if quiet_button(ui, &i18n::t("ButtonReset"), &palette).clicked()
                && win::msg::confirm(&i18n::t("TrayRunningTitle"), &i18n::t("ResetConfirmMessage"))
            {
                *draft = Draft::from_settings(&AppSettings::default());
            }
            if !draft.error.is_empty() {
                ui.label(RichText::new(&draft.error).color(palette.danger));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if accent_button(ui, &i18n::t("ButtonSave"), palette.accent).clicked() {
                    match draft.to_settings() {
                        Ok(settings) => action = Some(SettingsAction::Save(settings)),
                        Err(err) => draft.error = err,
                    }
                }
                if quiet_button(ui, &i18n::t("ButtonCancel"), &palette).clicked() {
                    action = Some(SettingsAction::Cancel);
                }
            });
        });
    });
    action
}

fn field(ui: &mut egui::Ui, label: &str, desc: &str, value: &mut String, unit: &str, range: crate::settings::Range) {
    let palette = theme::palette(ui);
    let invalid = value.parse::<f64>().ok().is_none_or(|n| !range.contains(n));
    let stroke = if invalid { palette.danger } else { palette.stroke };
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(5.0)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(label).size(13.0).color(palette.text_secondary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(unit).size(12.0).color(palette.text_tertiary));
                    ui.add(
                        egui::TextEdit::singleline(value)
                            .desired_width(88.0)
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::RIGHT_CENTER),
                    );
                });
            });
        });
    if invalid {
        ui.label(RichText::new(i18n::tf("IntegerRangeValidation", &[&range.min.to_string(), &range.max.to_string()])).size(11.0).color(palette.danger));
    }
    ui.label(RichText::new(desc).size(12.0).color(palette.text_tertiary));
    ui.add_space(8.0);
}

fn toggle(ui: &mut egui::Ui, label: &str, desc: &str, value: &mut bool) {
    let palette = theme::palette(ui);
    ui.checkbox(value, RichText::new(label).size(14.0).color(palette.text));
    ui.label(RichText::new(desc).size(12.0).color(palette.text_tertiary));
    ui.add_space(8.0);
}

fn accent_button(ui: &mut egui::Ui, text: &str, fill: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).size(14.0).color(Color32::WHITE))
            .fill(fill)
            .corner_radius(5)
            .min_size(egui::vec2(96.0, 36.0)),
    )
}

fn quiet_button(ui: &mut egui::Ui, text: &str, palette: &Palette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).size(14.0).color(palette.text))
            .fill(Color32::WHITE)
            .stroke(egui::Stroke::new(1.0, palette.stroke))
            .corner_radius(5)
            .min_size(egui::vec2(72.0, 36.0)),
    )
}

impl Draft {
    fn from_settings(settings: &AppSettings) -> Self {
        Self {
            section: 0,
            hover: settings.hover_delay_ms.to_string(),
            jitter: settings.jitter_tolerance_px.to_string(),
            auto_close: settings.auto_close_delay_ms.to_string(),
            width: settings.window_width.to_string(),
            height: settings.window_height.to_string(),
            center: settings.center_window,
            fade: settings.fade_in_duration_ms.to_string(),
            image_max: settings.image_max_dimension.to_string(),
            gif: settings.enable_gif_animation,
            quick: settings.show_quick_thumbnail,
            text_mb: settings.text_max_file_size_mb.to_string(),
            text_lines: settings.text_max_lines.to_string(),
            font_size: settings.text_font_size.to_string(),
            font_family: settings.text_font_family.clone(),
            markdown: settings.enable_markdown_rendering,
            syntax: settings.enable_syntax_highlighting,
            video_auto: settings.video_auto_play,
            video_muted: settings.video_muted,
            archive_expand: settings.archive_auto_expand,
            startup: settings.start_with_windows,
            language: settings.language.clone(),
            error: String::new(),
        }
    }

    fn to_settings(&self) -> Result<AppSettings, String> {
        let mut settings = AppSettings::default();
        settings.hover_delay_ms = parse_num(&self.hover, Limits::HOVER_DELAY_MS)?;
        settings.jitter_tolerance_px = parse_num(&self.jitter, Limits::JITTER_TOLERANCE_PX)?;
        settings.auto_close_delay_ms = parse_num(&self.auto_close, Limits::AUTO_CLOSE_DELAY_MS)?;
        settings.window_width = parse_f64(&self.width, Limits::WINDOW_WIDTH)?;
        settings.window_height = parse_f64(&self.height, Limits::WINDOW_HEIGHT)?;
        settings.center_window = self.center;
        settings.fade_in_duration_ms = parse_num(&self.fade, Limits::FADE_DURATION_MS)?;
        settings.image_max_dimension = parse_num(&self.image_max, Limits::IMAGE_MAX_DIMENSION)?;
        settings.enable_gif_animation = self.gif;
        settings.show_quick_thumbnail = self.quick;
        settings.text_max_file_size_mb = parse_num(&self.text_mb, Limits::TEXT_MAX_FILE_SIZE_MB)? as i64;
        settings.text_max_lines = parse_num(&self.text_lines, Limits::TEXT_MAX_LINES)?;
        settings.text_font_size = parse_num(&self.font_size, Limits::TEXT_FONT_SIZE)?;
        settings.text_font_family = if self.font_family.trim().is_empty() { settings.text_font_family } else { self.font_family.clone() };
        settings.enable_markdown_rendering = self.markdown;
        settings.enable_syntax_highlighting = self.syntax;
        settings.video_auto_play = self.video_auto;
        settings.video_muted = self.video_muted;
        settings.archive_auto_expand = self.archive_expand;
        settings.start_with_windows = self.startup;
        settings.language = self.language.clone();
        Ok(settings)
    }
}

fn parse_num(text: &str, range: crate::settings::Range) -> Result<i32, String> {
    Ok(parse_f64(text, range)?.round() as i32)
}

fn parse_f64(text: &str, range: crate::settings::Range) -> Result<f64, String> {
    let value = text.trim().parse::<f64>().map_err(|_| i18n::tf("IntegerRangeValidation", &[&range.min.to_string(), &range.max.to_string()]))?;
    if !range.contains(value) {
        return Err(i18n::tf("IntegerRangeValidation", &[&range.min.to_string(), &range.max.to_string()]));
    }
    Ok(value)
}

fn language_name(code: &str) -> String {
    i18n::languages().iter().find(|(c, _)| *c == code).map(|(_, name)| (*name).to_string()).unwrap_or_else(|| code.to_string())
}

fn save_settings(path: &std::path::Path, settings: &AppSettings) -> Result<AppSettings, String> {
    let mut service = SettingsService::with_path(path.to_path_buf());
    service.save(settings)
}

fn build_tray(settings: &AppSettings, paused: bool) -> Result<Tray, String> {
    let menu = tray_icon::menu::Menu::new();
    let pause = tray_icon::menu::MenuItem::with_id("pause", if paused { i18n::t("TrayResume") } else { i18n::t("TrayPause") }, true, None);
    let settings_item = tray_icon::menu::MenuItem::with_id("settings", i18n::t("TraySettings"), true, None);
    let logs = tray_icon::menu::MenuItem::with_id("logs", i18n::t("TrayOpenLog"), true, None);
    let exit = tray_icon::menu::MenuItem::with_id("exit", i18n::t("TrayExitApp"), true, None);
    menu.append(&pause).map_err(|err| err.to_string())?;
    menu.append(&settings_item).map_err(|err| err.to_string())?;
    menu.append(&tray_icon::menu::PredefinedMenuItem::separator()).map_err(|err| err.to_string())?;
    menu.append(&logs).map_err(|err| err.to_string())?;
    menu.append(&tray_icon::menu::PredefinedMenuItem::separator()).map_err(|err| err.to_string())?;
    menu.append(&exit).map_err(|err| err.to_string())?;
    let icon = match tray_icon::Icon::from_path(APP_ICON, Some((32, 32))) {
        Ok(icon) => icon,
        Err(err) => {
            logutil::warn(&format!("app icon {APP_ICON} failed: {err}"));
            tray_icon::Icon::from_resource(1, Some((32, 32)))
                .or_else(|_| tray_icon::Icon::from_rgba(tray_rgba(), 32, 32))
                .map_err(|err| err.to_string())?
        }
    };
    let tooltip = if paused { i18n::t("TrayPausedTooltip") } else { i18n::t("TrayTooltip") };
    let icon = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tooltip)
        .with_icon(icon)
        .build()
        .map_err(|err| err.to_string())?;
    let _ = settings;
    Ok(Tray { icon, pause })
}

fn sync_tray(tray: &Tray, paused: bool) {
    let label = if paused { i18n::t("TrayResume") } else { i18n::t("TrayPause") };
    tray.pause.set_text(label);
    let tip = if paused { i18n::t("TrayPausedTooltip") } else { i18n::t("TrayTooltip") };
    let _ = tray.icon.set_tooltip(Some(tip));
}

fn load_window_icon() -> Option<egui::IconData> {
    let image = image::ImageReader::open(APP_ICON).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let image = image.resize_exact(256, 256, image::imageops::FilterType::Lanczos3).to_rgba8();
    Some(egui::IconData { rgba: image.into_raw(), width: 256, height: 256 })
}

fn tray_rgba() -> Vec<u8> {
    let mut pixels = vec![0u8; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let dx = x as i32 - 15;
            let dy = y as i32 - 15;
            let i = (y * 32 + x) * 4;
            if dx * dx + dy * dy <= 196 {
                pixels[i] = 0x00;
                pixels[i + 1] = 0x5F;
                pixels[i + 2] = 0xB8;
                pixels[i + 3] = 255;
            }
            if dx * dx + dy * dy <= 25 {
                pixels[i] = 255;
                pixels[i + 1] = 255;
                pixels[i + 2] = 255;
                pixels[i + 3] = 255;
            }
        }
    }
    pixels
}

fn install_fonts(ctx: &egui::Context) {
    // A single-face .ttf is reliable. Collection files (.ttc) were leaving CJK as empty boxes.
    if let Some(bytes) = read_font(&["simhei.ttf", "msyh.ttf", "simsunb.ttf", "malgun.ttf"]) {
        let cjk = egui::FontInsert::new(
            "peek-cjk",
            egui::FontData::from_owned(bytes),
            vec![
                egui::InsertFontFamily { family: egui::FontFamily::Proportional, priority: egui::FontPriority::Lowest },
                egui::InsertFontFamily { family: egui::FontFamily::Monospace, priority: egui::FontPriority::Lowest },
            ],
        );
        ctx.add_font(cjk);
    } else {
        logutil::warn("no CJK font found; Chinese text will not render");
    }
    if let Some(bytes) = read_font(&["cascadiamono.ttf", "CascadiaMono.ttf", "consola.ttf"]) {
        ctx.add_font(egui::FontInsert::new(
            "peek-code",
            egui::FontData::from_owned(bytes),
            vec![egui::InsertFontFamily { family: egui::FontFamily::Monospace, priority: egui::FontPriority::Highest }],
        ));
    }
}

fn read_font(names: &[&str]) -> Option<Vec<u8>> {
    names.iter().find_map(|name| {
        let bytes = std::fs::read(std::path::Path::new(r"C:\Windows\Fonts").join(name)).ok()?;
        (!bytes.is_empty()).then_some(bytes)
    })
}

fn open_path(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

fn open_path_str(target: &str) {
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", target]).spawn();
}

fn nudge_preview(rect: PixelRect) {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
        SWP_NOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    use windows::core::PCWSTR;
    let title: Vec<u16> = std::ffi::OsStr::new(PREVIEW_TITLE).encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 as isize) | (WS_EX_TOOLWINDOW.0 as isize));
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE);
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, 4);
        let _ = HWND::default();
        let _ = RECT::default();
    }
}

fn now_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn start_watchdog() {
    thread::spawn(|| {
        let mut reported = false;
        loop {
            thread::sleep(Duration::from_secs(1));
            let last = PONG_MS.load(Ordering::Relaxed);
            if last == 0 {
                continue;
            }
            let stalled = now_ms().saturating_sub(last);
            if stalled > 3000 && !reported {
                logutil::warn(&format!("UI thread has not responded for {:.1}s", stalled as f64 / 1000.0));
                reported = true;
            } else if stalled < 1500 && reported {
                logutil::warn(&format!("UI thread responded again after a stall"));
                reported = false;
            }
        }
    });
}
