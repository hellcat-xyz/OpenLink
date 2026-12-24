//! Windows clipboard: event-driven change observation and plain-text read/write.
//!
//! A dedicated thread owns a message-only window. While automatic sharing is on, it is
//! registered with `AddClipboardFormatListener` and receives `WM_CLIPBOARDUPDATE`; nothing polls.
//! Each change publishes the clipboard sequence number on a `watch` channel, which coalesces
//! bursts. Writes made by OpenLink record the sequence number they produced, so the resulting
//! change is recognized as OpenLink's own and never sent back (loop prevention).
//!
//! This is the only module of the workspace with `unsafe` code (D-25): direct Win32 calls with
//! the invariants stated at each block. Opening the clipboard is retried a bounded number of
//! times because other programs hold it briefly.

#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use windows_sys::Win32::Foundation::{GlobalFree, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, CountClipboardFormats, EmptyClipboard,
    GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, WM_APP, WM_CLIPBOARDUPDATE,
    WM_CLOSE, WM_DESTROY, WNDCLASSW,
};

const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 0x0002;
const HWND_MESSAGE: isize = -3;
const MSG_LISTEN: u32 = WM_APP + 1;
const MSG_UNLISTEN: u32 = WM_APP + 2;
/// UTF-16 units read at most: 65,536 UTF-8 bytes never need more.
const MAX_UNITS: usize = 65_536;
const OPEN_ATTEMPTS: u32 = 8;

static CHANGES: OnceLock<watch::Sender<u32>> = OnceLock::new();

/// Text read from the clipboard.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipText {
    /// The text, without the terminating NUL.
    pub text: String,
    /// The source asked to keep it out of clipboard history and cloud sync (password managers).
    pub sensitive: bool,
    /// Clipboard sequence number when it was read.
    pub sequence: u32,
}

/// Why no text could be read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ClipError {
    /// The clipboard is empty.
    #[error("the clipboard is empty")]
    Empty,
    /// It holds something other than text (an image, files).
    #[error("the clipboard holds something other than text")]
    Unsupported,
    /// Another program kept it open.
    #[error("another program is using the clipboard; try again")]
    Busy,
    /// More than 64 KB of text.
    #[error("the copied text is larger than 64 KB")]
    TooLarge,
    /// A Windows call failed.
    #[error("Windows refused the clipboard operation")]
    Failed,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn format(name: &str) -> u32 {
    let name = wide(name);
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// The clipboard, opened by this thread; closed on drop.
struct Open;

impl Open {
    fn new(hwnd: HWND) -> Result<Self, ClipError> {
        for attempt in 0..OPEN_ATTEMPTS {
            // SAFETY: `hwnd` is our message-only window or null; OpenClipboard has no other
            // preconditions.
            if unsafe { OpenClipboard(hwnd) } != 0 {
                return Ok(Self);
            }
            std::thread::sleep(Duration::from_millis(10 * u64::from(attempt + 1)));
        }
        Err(ClipError::Busy)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard in `Open::new`.
        unsafe { CloseClipboard() };
    }
}

/// Reads a DWORD clipboard format, if present. The clipboard must be open.
fn dword(format_id: u32) -> Option<u32> {
    // SAFETY: the clipboard is open (caller); the handle is owned by the clipboard and only read
    // while locked, within its reported size.
    unsafe {
        if format_id == 0 || IsClipboardFormatAvailable(format_id) == 0 {
            return None;
        }
        let handle = GetClipboardData(format_id);
        if handle.is_null() {
            return Some(0);
        }
        if GlobalSize(handle) < 4 {
            return Some(0);
        }
        let ptr = GlobalLock(handle) as *const u32;
        if ptr.is_null() {
            return Some(0);
        }
        let value = ptr.read_unaligned();
        GlobalUnlock(handle);
        Some(value)
    }
}

fn sensitive_marked() -> bool {
    // Formats documented by Microsoft for apps that keep content out of clipboard history and
    // cloud clipboard; password managers set them.
    let exclude = format("ExcludeClipboardContentFromMonitorProcessing");
    // SAFETY: plain query; the clipboard is open (caller).
    let excluded = exclude != 0 && unsafe { IsClipboardFormatAvailable(exclude) } != 0;
    excluded
        || dword(format("CanIncludeInClipboardHistory")) == Some(0)
        || dword(format("CanUploadToCloudClipboard")) == Some(0)
}

/// The clipboard, owned by a background thread.
pub struct Clipboard {
    hwnd: usize,
    own: Arc<Mutex<VecDeque<u32>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Clipboard {
    /// Starts the window thread. Returns the clipboard and the change channel.
    pub fn start() -> Result<(Self, watch::Receiver<u32>), ClipError> {
        let (tx, rx) = watch::channel(0u32);
        if CHANGES.set(tx).is_err() {
            return Err(ClipError::Failed);
        }
        let (hwnd_tx, hwnd_rx) = std::sync::mpsc::channel::<usize>();
        let thread = std::thread::Builder::new()
            .name("openlink-clipboard".into())
            .spawn(move || window_thread(&hwnd_tx))
            .map_err(|_| ClipError::Failed)?;
        let hwnd = hwnd_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| ClipError::Failed)?;
        if hwnd == 0 {
            return Err(ClipError::Failed);
        }
        Ok((
            Self {
                hwnd,
                own: Arc::new(Mutex::new(VecDeque::new())),
                thread: Some(thread),
            },
            rx,
        ))
    }

    fn hwnd(&self) -> HWND {
        self.hwnd as HWND
    }

    /// Starts or stops change notifications (only needed for automatic sharing).
    pub fn set_listening(&self, on: bool) {
        // SAFETY: posting to our own live window; the window thread handles the message.
        unsafe {
            PostMessageW(
                self.hwnd(),
                if on { MSG_LISTEN } else { MSG_UNLISTEN },
                0,
                0,
            )
        };
    }

    /// Whether this sequence number was produced by one of OpenLink's own writes.
    pub fn is_own(&self, sequence: u32) -> bool {
        self.own
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&sequence)
    }

    /// The current sequence number.
    pub fn sequence() -> u32 {
        // SAFETY: no preconditions.
        unsafe { GetClipboardSequenceNumber() }
    }

    /// Reads Unicode text. Other formats are never read.
    pub fn read_text(&self) -> Result<ClipText, ClipError> {
        // SAFETY: plain queries.
        let available = unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } != 0;
        if !available {
            // SAFETY: plain query.
            return Err(if unsafe { CountClipboardFormats() } == 0 {
                ClipError::Empty
            } else {
                ClipError::Unsupported
            });
        }
        let _open = Open::new(self.hwnd())?;
        let sequence = Self::sequence();
        let sensitive = sensitive_marked();
        // SAFETY: the clipboard is open; the handle belongs to the clipboard. It is read only
        // while locked and only within the size GlobalSize reports, stopping at the first NUL.
        let text = unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return Err(ClipError::Empty);
            }
            let units = GlobalSize(handle) / 2;
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                return Err(ClipError::Failed);
            }
            // Scan at most MAX_UNITS + 1 units, so a huge clipboard costs no more than that.
            let slice = std::slice::from_raw_parts(ptr, units.min(MAX_UNITS + 1));
            let result = match slice.iter().position(|&u| u == 0) {
                Some(len) => String::from_utf16(&slice[..len]).map_err(|_| ClipError::Unsupported),
                None if units <= MAX_UNITS => {
                    String::from_utf16(slice).map_err(|_| ClipError::Unsupported)
                }
                None => Err(ClipError::TooLarge),
            };
            GlobalUnlock(handle);
            result?
        };
        if text.is_empty() {
            return Err(ClipError::Empty);
        }
        Ok(ClipText {
            text,
            sensitive,
            sequence,
        })
    }

    /// Writes Unicode text, marked to stay out of history and cloud sync when `sensitive`.
    /// Records the resulting sequence number as OpenLink's own.
    pub fn write_text(&self, text: &str, sensitive: bool) -> Result<(), ClipError> {
        let units = wide(text);
        let result = {
            let _open = Open::new(self.hwnd())?;
            // SAFETY: the clipboard is open by this thread with our window as owner. The memory
            // is allocated movable, filled while locked within its size, and owned by the
            // clipboard once SetClipboardData succeeds; on failure `set_data` frees it.
            unsafe {
                if EmptyClipboard() == 0 {
                    Err(ClipError::Failed)
                } else {
                    set_data(CF_UNICODETEXT, bytemuck_u16(&units)).and_then(|()| {
                        if sensitive {
                            set_data(format("CanIncludeInClipboardHistory"), &0u32.to_ne_bytes())?;
                            set_data(format("CanUploadToCloudClipboard"), &0u32.to_ne_bytes())?;
                            set_data(
                                format("ExcludeClipboardContentFromMonitorProcessing"),
                                &0u32.to_ne_bytes(),
                            )?;
                        }
                        Ok(())
                    })
                }
            }
        };
        // Whatever happened after EmptyClipboard, the resulting change is OpenLink's own and must
        // never be sent back as a user copy.
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        if own.len() == 16 {
            own.pop_front();
        }
        own.push_back(Self::sequence());
        result
    }
}

fn bytemuck_u16(units: &[u16]) -> &[u8] {
    // SAFETY: u16 has no padding; the byte view covers exactly the same memory.
    unsafe { std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), std::mem::size_of_val(units)) }
}

/// Copies `bytes` into a movable global block and hands it to the clipboard.
///
/// # Safety
/// The clipboard must be open by this thread and emptied by it.
unsafe fn set_data(format_id: u32, bytes: &[u8]) -> Result<(), ClipError> {
    if format_id == 0 {
        return Err(ClipError::Failed);
    }
    // SAFETY: see the function contract; the block is written within its allocated size.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if block.is_null() {
            return Err(ClipError::Failed);
        }
        let ptr = GlobalLock(block).cast::<u8>();
        if ptr.is_null() {
            GlobalFree(block);
            return Err(ClipError::Failed);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        GlobalUnlock(block);
        if SetClipboardData(format_id, block).is_null() {
            GlobalFree(block);
            return Err(ClipError::Failed);
        }
    }
    Ok(())
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: our window; WM_CLOSE unregisters the listener and destroys it on its thread.
        unsafe { PostMessageW(self.hwnd(), WM_CLOSE, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => {
            if let Some(tx) = CHANGES.get() {
                tx.send_replace(Clipboard::sequence());
            }
            0
        }
        MSG_LISTEN => {
            // SAFETY: our window on its own thread. Registering twice is harmless.
            unsafe { AddClipboardFormatListener(hwnd) };
            0
        }
        MSG_UNLISTEN => {
            // SAFETY: as above; removing an unregistered window fails harmlessly.
            unsafe { RemoveClipboardFormatListener(hwnd) };
            0
        }
        WM_CLOSE => {
            // SAFETY: our window on its own thread.
            unsafe {
                RemoveClipboardFormatListener(hwnd);
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: default handling for every other message.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn window_thread(hwnd_tx: &std::sync::mpsc::Sender<usize>) {
    let class = wide("OpenLinkClipboardWindow");
    // SAFETY: standard message-only window creation on this thread; the class name buffer
    // outlives both calls, and the message loop below runs on the same thread.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&raw const wc);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE as HWND,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        let _ = hwnd_tx.send(hwnd as usize);
        if hwnd.is_null() {
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Uses the real Windows clipboard of the test machine: writes synthetic text, reads it back,
    /// checks that OpenLink's own write is recognized and that a change notification arrives.
    #[test]
    #[ignore = "writes to this machine's real Windows clipboard; run with --ignored"]
    fn write_read_and_own_change_detection() {
        let (clipboard, mut changes) = Clipboard::start().unwrap();
        clipboard.set_listening(true);
        std::thread::sleep(Duration::from_millis(100));
        let text = "OpenLink test 👩‍💻\r\nzweite Zeile\t";
        clipboard.write_text(text, true).unwrap();
        let read = clipboard.read_text().unwrap();
        assert_eq!(read.text, text);
        assert!(
            read.sensitive,
            "exclusion formats are set for sensitive writes"
        );
        assert!(clipboard.is_own(read.sequence), "own write recognized");
        // The listener reported the change (event-driven, no polling).
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while *changes.borrow_and_update() == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(clipboard.is_own(*changes.borrow()));
        clipboard.write_text("plain", false).unwrap();
        let plain = clipboard.read_text().unwrap();
        assert!(!plain.sensitive);
        assert_eq!(plain.text, "plain");
        clipboard.set_listening(false);
    }
}
