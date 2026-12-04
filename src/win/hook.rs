use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HHOOK, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT,
    WH_MOUSE_LL,
};

use crate::hover::{HoverDetector, HoverEvent};

static HOOK_ID: AtomicUsize = AtomicUsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);
/// While set, the hook thread keeps tracking the cursor but emits nothing.
static PAUSED: AtomicBool = AtomicBool::new(false);
/// Resume starts a new hover from wherever the pointer already is.
static REARM: AtomicBool = AtomicBool::new(false);

pub struct MouseHook {
    rx: Receiver<HoverEvent>,
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl MouseHook {
    pub fn start(hover_ms: u64, jitter_px: i32) -> Result<Self, String> {
        STOP.store(false, Ordering::SeqCst);
        PAUSED.store(false, Ordering::SeqCst);
        REARM.store(false, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("peek-mouse-hook".into())
            .spawn(move || hook_thread(hover_ms, jitter_px, tx, stop_rx, ready_tx))
            .map_err(|err| err.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self { rx, stop: stop_tx, thread: Some(thread) }),
            Ok(Err(err)) => Err(err),
            Err(_) => Err("mouse hook thread did not start within 5 seconds".into()),
        }
    }

    pub fn try_recv(&self) -> Option<HoverEvent> {
        self.rx.try_recv().ok()
    }

    pub fn update_settings(&self, _hover_ms: u64, _jitter_px: i32) {
        // Settings are read from atomics so the hook thread can pick them up.
    }

    /// Pause suppresses hover events. Resuming rearms the detector so a pointer that
    /// is already resting on a file can preview again without a large movement.
    pub fn set_paused(&self, paused: bool) {
        PAUSED.store(paused, Ordering::Release);
        if !paused {
            REARM.store(true, Ordering::Release);
        }
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        STOP.store(true, Ordering::SeqCst);
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

static HOVER_MS: AtomicI32 = AtomicI32::new(400);
static JITTER: AtomicI32 = AtomicI32::new(8);

pub fn publish_settings(hover_ms: u64, jitter_px: i32) {
    HOVER_MS.store(hover_ms as i32, Ordering::Relaxed);
    JITTER.store(jitter_px, Ordering::Relaxed);
}

fn hook_thread(
    hover_ms: u64,
    jitter_px: i32,
    tx: std::sync::mpsc::Sender<HoverEvent>,
    stop_rx: Receiver<()>,
    ready_tx: std::sync::mpsc::Sender<Result<(), String>>,
) {
    publish_settings(hover_ms, jitter_px);
    let hook = unsafe {
        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0)
            .map_err(|err| format!("failed to install mouse hook: {err}"))
    };
    let hook = match hook {
        Ok(hook) => hook,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    HOOK_ID.store(hook.0 as usize, Ordering::SeqCst);
    let _ = ready_tx.send(Ok(()));

    let mut detector = HoverDetector::new(Duration::from_millis(hover_ms as u64), jitter_px);
    let mut last_x = i32::MIN;
    let mut last_y = i32::MIN;
    while !STOP.load(Ordering::SeqCst) && stop_rx.try_recv().is_err() {
        unsafe {
            // MWMO_INPUTAVAILABLE wakes for a hook message that arrived while we were
            // outside the wait. Without it Windows can drop the low-level hook, and
            // mouse moves never arrive again until the process is restarted.
            let _ = MsgWaitForMultipleObjectsEx(None, 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let hover_ms = HOVER_MS.load(Ordering::Relaxed).max(60) as u64;
        let jitter = JITTER.load(Ordering::Relaxed);
        detector.update_settings(Duration::from_millis(hover_ms), jitter);
        // Cursor polling is the source of truth. A low-level hook that Windows has
        // removed (callback was late, or the tray menu stalled the installing thread)
        // stops delivering WM_MOUSEMOVE forever; GetCursorPos still works.
        let (x, y) = crate::win::dpi::cursor_pos();
        if REARM.swap(false, Ordering::AcqRel) {
            detector = HoverDetector::new(Duration::from_millis(hover_ms), jitter);
            last_x = i32::MIN;
            last_y = i32::MIN;
        }
        let paused = PAUSED.load(Ordering::Acquire);
        if paused {
            last_x = x;
            last_y = y;
        } else if x != last_x || y != last_y {
            last_x = x;
            last_y = y;
            if let Some(event) = detector.on_move(x, y, Instant::now()) {
                let _ = tx.send(event);
            }
        }
        if !paused {
            if let Some(event) = detector.poll(Instant::now()) {
                let _ = tx.send(event);
            }
        }
    }
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
    HOOK_ID.store(0, Ordering::SeqCst);
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Position is read with GetCursorPos on this thread. The callback only has
    // to return quickly so Windows does not remove the hook.
    let hook = HHOOK(HOOK_ID.load(Ordering::Relaxed) as *mut _);
    CallNextHookEx(Some(hook), code, wparam, lparam)
}
