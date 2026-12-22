//! UI Automation may block inside Explorer. Keep it off both message loops.
use crate::config::LyricStyleConfig;
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use std::sync::{
    atomic::{AtomicIsize, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::{
    Foundation::{COLORREF, HWND, POINT, RECT, SIZE},
    Graphics::Gdi::*,
    System::{
        Com::*,
        Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId},
    },
    UI::{Accessibility::*, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

pub(in crate::window) struct Taskbar {
    frames: Sender<Frame>,
    active: Arc<AtomicIsize>,
}

struct Frame {
    text: Vec<u16>,
    family: Vec<u16>,
    size: u32,
    weight: i32,
    italic: bool,
    color: (u8, u8, u8),
    outline: (u8, u8, u8),
    outline_width: u32,
    playing: bool,
}

impl Taskbar {
    pub(in crate::window) fn start() -> Self {
        let (frames, rx) = unbounded();
        let active = Arc::new(AtomicIsize::new(0));
        let status = active.clone();
        thread::spawn(move || run(rx, status));
        Self { frames, active }
    }

    pub(in crate::window) fn update(
        &self,
        text: &str,
        playing: bool,
        style: &LyricStyleConfig,
        family: &str,
    ) {
        let font = crate::window::render::taskbar_style(style);
        let _ = self.frames.send(Frame {
            text: text.encode_utf16().collect(),
            family: family.encode_utf16().chain([0]).collect(),
            size: style.taskbar_font_size,
            weight: if font.bold { 700 } else { 400 },
            italic: font.italic.unwrap_or(style.font_italic),
            color: crate::window::render::parse_rrggbb(&font.color).unwrap_or((255, 255, 255)),
            outline: font
                .outline_color
                .as_deref()
                .and_then(crate::window::render::parse_rrggbb)
                .unwrap_or_default(),
            outline_width: font.outline_width,
            playing,
        });
    }

    pub(in crate::window) fn handle(&self) -> HWND {
        HWND(self.active.load(Ordering::Acquire) as *mut _)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Slot {
    parent: isize,
    x: i32,
    width: i32,
    height: i32,
    dpi: u32,
}

fn observe(tx: Sender<Option<Slot>>) {
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        if let Ok(uia) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        {
            loop {
                let started = Instant::now();
                let result = measure(&uia);
                // Do not publish geometry from an Explorer that stopped responding.
                let current = if started.elapsed() < Duration::from_secs(3) {
                    result
                } else {
                    None
                };
                if tx.send(current).is_err() {
                    break;
                }
                thread::sleep(Duration::from_secs(1));
            }
        }
        CoUninitialize();
    }
}

unsafe fn measure(uia: &IUIAutomation) -> Option<Slot> {
    let bar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
    let mut rect = RECT::default();
    GetWindowRect(bar, &mut rect).ok()?;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let dpi = GetDpiForWindow(bar);
    if height < 20 || height > 256 || height >= width || !(72..=768).contains(&dpi) {
        return None;
    }

    // Cache shell geometry in one traversal. Avoid reading window names.
    let content = FindWindowExW(
        bar,
        None,
        w!("Windows.UI.Composition.DesktopWindowContentBridge"),
        None,
    )
    .unwrap_or(bar);
    let root = uia.ElementFromHandle(content).ok()?;
    let cache = uia.CreateCacheRequest().ok()?;
    cache.SetTreeFilter(&uia.RawViewCondition().ok()?).ok()?;
    for prop in [
        UIA_BoundingRectanglePropertyId,
        UIA_ClassNamePropertyId,
        UIA_ControlTypePropertyId,
        UIA_AutomationIdPropertyId,
    ] {
        cache.AddProperty(prop).ok()?;
    }
    let all = root
        .FindAllBuildCache(
            TreeScope_Descendants,
            &uia.CreateTrueCondition().ok()?,
            &cache,
        )
        .ok()?;
    let mut occupied = Vec::new();
    let mut tray = width;
    let mut start = false;
    let mut repeater = false;
    if let Ok(notify) = FindWindowExW(bar, None, w!("TrayNotifyWnd"), None) {
        let mut bounds = RECT::default();
        if GetWindowRect(notify, &mut bounds).is_ok() && bounds.right > bounds.left {
            tray = tray.min(bounds.left - rect.left);
        }
    }
    for i in 0..all.Length().ok()? {
        let item = all.GetElement(i).ok()?;
        let r = item.CachedBoundingRectangle().ok()?;
        if r.right <= r.left || r.bottom <= rect.top || r.top >= rect.bottom {
            continue;
        }
        let class = item.CachedClassName().ok()?.to_string();
        let kind = item.CachedControlType().ok()?;
        let left = r.left - rect.left;
        let id = item.CachedAutomationId().ok()?;
        let id = id.as_wide();
        let is_start = id.iter().copied().eq("StartButton".encode_utf16());
        let widgets = id.iter().copied().eq("WidgetsButton".encode_utf16());
        start |= is_start;
        repeater |= id.iter().copied().eq("TaskbarFrameRepeater".encode_utf16());
        if (class.starts_with("SystemTray.") && class.contains("Button"))
            || id.iter().copied().eq("SystemTrayIcon".encode_utf16())
            || id.iter().copied().eq("NotifyItemIcon".encode_utf16())
        {
            tray = tray.min(left);
        }
        let task = class.starts_with("Taskbar.") && class.contains("Button");
        if is_start
            || widgets
            || task
            || kind == UIA_ButtonControlTypeId
            || kind == UIA_ListItemControlTypeId
            || kind == UIA_EditControlTypeId
            || class.contains("SearchBox")
        {
            occupied.push((left, r.right - rect.left));
        }
    }
    if !start || !repeater || tray >= width || tray <= 0 {
        return None;
    }
    occupied.push((tray, width));
    // Argus and similar monitors are siblings of the XAML bridge, outside
    // the UI Automation subtree above. Sample them last, after the slow query.
    reserve_widgets(bar, rect, &mut occupied)?;
    let (x, width) = super::free_span(width, dpi, occupied)?;
    Some(Slot {
        parent: bar.0 as isize,
        x,
        width,
        height,
        dpi,
    })
}

/// Reserve the visible part of every third-party taskbar child. Explorer's
/// own containers can span the entire screen, and the lyric child must never
/// reserve its previous position or it will oscillate between two gaps.
unsafe fn reserve_widgets(bar: HWND, rect: RECT, occupied: &mut Vec<(i32, i32)>) -> Option<()> {
    let mut shell_pid = 0;
    if GetWindowThreadProcessId(bar, Some(&mut shell_pid)) == 0 {
        return None;
    }
    let own_pid = GetCurrentProcessId();
    let mut previous = HWND::default();
    // FindWindowEx enumerates only direct children. Bound the walk in case
    // Explorer is repeatedly reordering windows while we measure them.
    for _ in 0..256 {
        let Ok(child) = FindWindowExW(bar, previous, None, None) else {
            return Some(());
        };
        previous = child;
        let mut pid = 0;
        if GetWindowThreadProcessId(child, Some(&mut pid)) == 0 {
            return None;
        }
        if pid == shell_pid || pid == own_pid || !IsWindowVisible(child).as_bool() {
            continue;
        }
        let mut bounds = RECT::default();
        GetWindowRect(child, &mut bounds).ok()?;
        if bounds.bottom > rect.top && bounds.top < rect.bottom {
            let left = bounds.left.max(rect.left);
            let right = bounds.right.min(rect.right);
            if left < right {
                occupied.push((left - rect.left, right - rect.left));
            }
        }
    }
    None
}

struct Child(HWND);

impl Drop for Child {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

impl Child {
    unsafe fn create(slot: Slot) -> Option<Self> {
        let parent = HWND(slot.parent as *mut _);
        if FindWindowW(w!("Shell_TrayWnd"), None).ok()? != parent {
            return None;
        }
        Self::create_on(parent, slot)
    }

    unsafe fn create_on(parent: HWND, slot: Slot) -> Option<Self> {
        let shell = GetWindowThreadProcessId(parent, None);
        if shell == 0 {
            return None;
        }
        let child = Self(
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
                w!("STATIC"),
                None,
                WS_CHILD,
                slot.x,
                0,
                slot.width,
                slot.height,
                parent,
                None,
                None,
                None,
            )
            .ok()?,
        );
        // Cross-process parenting implicitly joins input queues.
        if shell != GetCurrentThreadId() {
            let _ = AttachThreadInput(GetCurrentThreadId(), shell, false);
        }
        Some(child)
    }
}

fn run(rx: Receiver<Frame>, active: Arc<AtomicIsize>) {
    let (tx, slots) = unbounded();
    thread::spawn(move || observe(tx));
    let mut child: Option<Child> = None;
    let mut slot = None;
    let mut frame = None;
    let mut last = Instant::now();
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
        }
        let mut dirty = false;
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(f) => {
                frame = Some(rx.try_iter().last().unwrap_or(f));
                dirty = true;
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Some(next) = slots.try_iter().last() {
            last = Instant::now();
            if slot != next {
                child = None;
                slot = next;
            }
            dirty |= child.is_none();
        }
        if last.elapsed() > Duration::from_secs(3)
            || child
                .as_ref()
                .is_some_and(|c| unsafe { !IsWindow(c.0).as_bool() })
        {
            child = None;
            slot = None;
        }
        if let (true, Some(s), Some(f)) = (dirty, slot, &frame) {
            unsafe {
                if child.is_none() {
                    child = Child::create(s);
                }
                if let Some(c) = &child {
                    if !paint(c.0, s, f) {
                        child = None;
                    }
                }
            }
        }
        let handle = child.as_ref().map_or(0, |child| child.0.0 as isize);
        if active.swap(handle, Ordering::AcqRel) != handle {
            log::info!("Taskbar lyrics active: {}", child.is_some());
        }
    }
}

// Render a grayscale GDI glyph mask into a top-down DIB, then composite a
// configured outline and premultiplied BGRA for the layered child.
unsafe fn paint(hwnd: HWND, slot: Slot, frame: &Frame) -> bool {
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() {
        return false;
    }
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = slot.width;
    info.bmiHeader.biHeight = -slot.height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut bits = std::ptr::null_mut();
    let Ok(bitmap) = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(dc);
        return false;
    };
    let old_bitmap = SelectObject(dc, bitmap);
    let font = CreateFontW(
        -super::font_pixels(frame.size, slot.dpi, slot.height),
        0,
        0,
        0,
        frame.weight,
        frame.italic as u32,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        0,
        0,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        PCWSTR(frame.family.as_ptr()),
    );
    let old_font = SelectObject(dc, font);
    if old_bitmap.is_invalid() || old_font.is_invalid() || bits.is_null() {
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap);
        let _ = DeleteObject(font);
        return false;
    }
    let len = (slot.width * slot.height) as usize;
    std::ptr::write_bytes(bits.cast::<u32>(), 0, len);
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, COLORREF(0xffffff));
    let radius = ((frame.outline_width.min(16) * slot.dpi + 48) / 96) as i32;
    let radius =
        radius.min((slot.height - super::font_pixels(frame.size, slot.dpi, slot.height)) / 2);
    let mut rect = RECT {
        left: 2 + radius,
        top: 0,
        right: slot.width - 2 - radius,
        bottom: slot.height,
    };
    let mut line = frame.text.clone();
    let ok = line.is_empty()
        || DrawTextW(
            dc,
            &mut line,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        ) > 0;
    let _ = GdiFlush();
    let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), len);
    super::composite(
        pixels,
        slot.width as usize,
        radius as usize,
        frame.color,
        frame.outline,
    );
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: if frame.playing { 255 } else { 180 },
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let size = SIZE {
        cx: slot.width,
        cy: slot.height,
    };
    let ok = ok
        && UpdateLayeredWindow(
            hwnd,
            None,
            None,
            Some(&size),
            dc,
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .is_ok()
        && SetWindowPos(
            hwnd,
            HWND_TOP,
            slot.x,
            0,
            slot.width,
            slot.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
        .is_ok();
    let _ = SelectObject(dc, old_font);
    let _ = SelectObject(dc, old_bitmap);
    let _ = DeleteObject(font);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(dc);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    // Use a hidden local parent so Windows CI never modifies Explorer.
    #[test]
    fn layered_lyric_child_paints_and_releases() {
        unsafe {
            let parent = Child(
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    800,
                    48,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let slot = Slot {
                parent: parent.0 .0 as isize,
                x: 200,
                width: 300,
                height: 48,
                dpi: 96,
            };
            let child = Child::create_on(parent.0, slot).unwrap();
            let hwnd = child.0;
            let mut frame = Frame {
                text: "沿着晚风，听见远方".encode_utf16().collect(),
                family: "Microsoft YaHei".encode_utf16().chain([0]).collect(),
                size: 20,
                weight: 400,
                italic: false,
                color: (255, 255, 255),
                outline: (0, 0, 0),
                outline_width: 1,
                playing: true,
            };
            assert!(paint(hwnd, slot, &frame));
            assert_eq!(GetParent(hwnd).unwrap(), parent.0);
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds).unwrap();
            assert_eq!(bounds.right - bounds.left, 300);
            frame.text.clear();
            assert!(paint(hwnd, slot, &frame));
            drop(child);
            assert!(!IsWindow(hwnd).as_bool());
        }
    }
}
