use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HHOOK, MSG, MSLLHOOKSTRUCT, MWMO_NONE, PM_REMOVE,
    QS_ALLINPUT, WH_MOUSE_LL, WM_MOUSEMOVE,
};

use crate::hover::{HoverDetector, HoverEvent};

static POS_X: AtomicI32 = AtomicI32::new(0);
static POS_Y: AtomicI32 = AtomicI32::new(0);
static SEQ: AtomicU64 = AtomicU64::new(0);
static HOOK_ID: AtomicUsize = AtomicUsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

pub struct MouseHook {
    rx: Receiver<HoverEvent>,
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl MouseHook {
    pub fn start(hover_ms: u64, jitter_px: i32) -> Result<Self, String> {
        STOP.store(false, Ordering::SeqCst);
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
    let mut last_seq = 0u64;
    while !STOP.load(Ordering::SeqCst) && stop_rx.try_recv().is_err() {
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, 10, QS_ALLINPUT, MWMO_NONE);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let hover_ms = HOVER_MS.load(Ordering::Relaxed).max(60) as u64;
        let jitter = JITTER.load(Ordering::Relaxed);
        detector.update_settings(Duration::from_millis(hover_ms), jitter);
        let (x, y, seq) = load_pos();
        if seq != last_seq {
            last_seq = seq;
            if let Some(event) = detector.on_move(x, y, Instant::now()) {
                let _ = tx.send(event);
            }
        }
        if let Some(event) = detector.poll(Instant::now()) {
            let _ = tx.send(event);
        }
    }
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
    HOOK_ID.store(0, Ordering::SeqCst);
}

fn load_pos() -> (i32, i32, u64) {
    loop {
        let start = SEQ.load(Ordering::Acquire);
        if start % 2 == 1 {
            std::thread::yield_now();
            continue;
        }
        let x = POS_X.load(Ordering::Relaxed);
        let y = POS_Y.load(Ordering::Relaxed);
        let end = SEQ.load(Ordering::Acquire);
        if start == end {
            return (x, y, end);
        }
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 == WM_MOUSEMOVE as usize {
        let data = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        SEQ.fetch_add(1, Ordering::Release);
        POS_X.store(data.pt.x, Ordering::Relaxed);
        POS_Y.store(data.pt.y, Ordering::Relaxed);
        SEQ.fetch_add(1, Ordering::Release);
    }
    let hook = HHOOK(HOOK_ID.load(Ordering::Relaxed) as *mut _);
    CallNextHookEx(Some(hook), code, wparam, lparam)
}

#[allow(dead_code)]
fn _point(point: POINT) -> POINT {
    point
}
