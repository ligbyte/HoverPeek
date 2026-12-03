use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{GUID, PCWSTR};
use windows::Win32::Media::MediaFoundation::{
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFStartup, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFVideoFormat_RGB32, IMFAttributes, IMFSourceReader,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VT_I8;

use crate::imaging::{self, DecodedImage};
use crate::logutil;

static STARTED: AtomicBool = AtomicBool::new(false);

pub fn warm_up() {
    thread::spawn(|| {
        let _ = ensure_mf();
    });
}

fn ensure_mf() -> Result<(), String> {
    if STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|err| err.to_string()) }
}

#[derive(Clone)]
pub struct VideoFrame {
    pub image: DecodedImage,
    pub seq: u64,
}

pub struct VideoPlayer {
    stop: Arc<AtomicBool>,
    frame: Arc<Mutex<Option<VideoFrame>>>,
    error: Arc<Mutex<Option<String>>>,
}

impl VideoPlayer {
    pub fn spawn(path: String, muted: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let frame = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let seq = Arc::new(AtomicU64::new(0));
        let stop2 = Arc::clone(&stop);
        let frame2 = Arc::clone(&frame);
        let error2 = Arc::clone(&error);
        let seq2 = Arc::clone(&seq);
        thread::spawn(move || {
            if let Err(err) = play(&path, muted, &stop2, &frame2, &seq2) {
                logutil::warn(&format!("video preview failed: {err}"));
                *error2.lock().unwrap_or_else(|e| e.into_inner()) = Some(err);
            }
        });
        Self { stop, frame, error }
    }

    pub fn latest(&self) -> Option<VideoFrame> {
        self.frame.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn play(
    path: &str,
    _muted: bool,
    stop: &AtomicBool,
    frame: &Mutex<Option<VideoFrame>>,
    seq: &AtomicU64,
) -> Result<(), String> {
    ensure_mf()?;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = play_inner(path, stop, frame, seq);
        CoUninitialize();
        result
    }
}

unsafe fn play_inner(
    path: &str,
    stop: &AtomicBool,
    frame: &Mutex<Option<VideoFrame>>,
    seq: &AtomicU64,
) -> Result<(), String> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let attributes = reader_attributes()?;
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    while !stop.load(Ordering::SeqCst) {
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes).map_err(|err| err.to_string())?;
        configure_rgb(&reader)?;
        let mut started = Instant::now();
        let mut origin = None::<i64>;
        // Consecutive end-of-stream reads after a seek. One stale flag is ignored;
        // a reader that never restarts is opened again, and the last frame stays visible.
        let mut eos_run = 0u8;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            reader
                .ReadSample(stream, 0, None, Some(&mut flags), Some(&mut timestamp), Some(&mut sample))
                .map_err(|err| err.to_string())?;
            if flags & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                configure_rgb(&reader)?;
            }
            if let Some(sample) = sample {
                if publish_sample(&reader, stream, &sample, frame, seq)? {
                    eos_run = 0;
                    pace(timestamp, &mut origin, &started);
                }
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                // Seek on the same reader. The last published frame stays up, so the
                // loop does not flash the poster or an empty window.
                eos_run = eos_run.saturating_add(1);
                if eos_run > 2 || seek_to_start(&reader).is_err() {
                    break;
                }
                started = Instant::now();
                origin = None;
            }
        }
    }
    Ok(())
}

unsafe fn publish_sample(
    reader: &IMFSourceReader,
    stream: u32,
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
    frame: &Mutex<Option<VideoFrame>>,
    seq: &AtomicU64,
) -> Result<bool, String> {
    let buffer = sample.ConvertToContiguousBuffer().map_err(|err| err.to_string())?;
    let mut ptr = std::ptr::null_mut();
    let mut length = 0u32;
    buffer.Lock(&mut ptr, None, Some(&mut length)).map_err(|err| err.to_string())?;
    let bytes = std::slice::from_raw_parts(ptr, length as usize).to_vec();
    let _ = buffer.Unlock();
    let media_type = reader.GetCurrentMediaType(stream).map_err(|err| err.to_string())?;
    let packed = media_type.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|err| err.to_string())?;
    let width = (packed >> 32) as u32;
    let height = (packed & 0xFFFF_FFFF) as u32;
    if width == 0 || height == 0 {
        return Ok(false);
    }
    let stride = (length as usize) / height as usize;
    let mut bgra = bytes;
    imaging::normalize_alpha(&mut bgra);
    let rgba = imaging::bgra_to_rgba(&bgra, width, height, stride.max(width as usize * 4));
    let image = DecodedImage::from_rgba(rgba, width, height, Some("VIDEO".into()));
    let id = seq.fetch_add(1, Ordering::Relaxed) + 1;
    *frame.lock().unwrap_or_else(|err| err.into_inner()) = Some(VideoFrame { image, seq: id });
    Ok(true)
}

fn pace(timestamp: i64, origin: &mut Option<i64>, started: &Instant) {
    if origin.is_none() {
        *origin = Some(timestamp);
    }
    if let Some(origin) = *origin {
        let due = Duration::from_nanos(((timestamp - origin).max(0) as u64) * 100);
        let elapsed = started.elapsed();
        if due > elapsed {
            thread::sleep(due - elapsed);
        }
    }
}

unsafe fn seek_to_start(reader: &IMFSourceReader) -> Result<(), String> {
    let mut position = PROPVARIANT::default();
    let inner = &mut *position.Anonymous.Anonymous;
    inner.vt = VT_I8;
    inner.Anonymous.hVal = 0;
    let format = GUID::zeroed();
    reader.SetCurrentPosition(&format, &position).map_err(|err| err.to_string())
}

unsafe fn reader_attributes() -> Result<IMFAttributes, String> {
    let mut attributes = None;
    MFCreateAttributes(&mut attributes, 4).map_err(|err| err.to_string())?;
    let attributes = attributes.ok_or_else(|| "media foundation attributes were not created".to_string())?;
    attributes
        .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
        .map_err(|err| err.to_string())?;
    attributes
        .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
        .map_err(|err| err.to_string())?;
    Ok(attributes)
}

unsafe fn configure_rgb(reader: &IMFSourceReader) -> Result<(), String> {
    let media_type = MFCreateMediaType().map_err(|err| err.to_string())?;
    media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|err| err.to_string())?;
    media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(|err| err.to_string())?;
    reader
        .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &media_type)
        .map_err(|err| err.to_string())?;
    Ok(())
}
