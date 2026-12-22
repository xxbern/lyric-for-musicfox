//! winit handles WM_DPICHANGED. Only constrain a settled window that exceeds
//! the destination work area, keeping its pre-clamp logical client size.
#[derive(Default)]
pub(super) struct WorkArea {
    last: Option<([i32; 4], u32)>,
    preferred: Option<[f64; 2]>,
    applied: Option<[i32; 2]>,
}

impl WorkArea {
    fn size(
        &mut self,
        work: [i32; 4],
        dpi: u32,
        client: [i32; 2],
        frame: [i32; 2],
    ) -> Option<[i32; 2]> {
        let screen = (work, dpi);
        let scale = dpi as f64 / 96.;
        if self.last == Some(screen) {
            if self.applied != Some(client) {
                // A resize on the same display is a new user preference.
                self.preferred = Some(client.map(|n| n as f64 / scale));
                self.applied = Some(client);
            }
            return None;
        }
        self.last = Some(screen);
        let desired = self
            .preferred
            .unwrap_or_else(|| client.map(|n| n as f64 / scale));
        let target = desired.map(|n| (n * scale).round() as i32);
        let fit = [
            target[0].min(work[2] - work[0] - frame[0]),
            target[1].min(work[3] - work[1] - frame[1]),
        ];
        self.applied = Some(fit);
        self.preferred = Some(desired);
        (fit != client && fit[0] > 0 && fit[1] > 0).then_some(fit)
    }

    #[cfg(windows)]
    pub(super) fn check(&mut self, window: &slint::Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::{HWND, RECT},
            Graphics::Gdi::*,
            UI::{
                HiDpi::GetDpiForWindow,
                Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
                WindowsAndMessaging::*,
            },
        };
        let handle = window.window_handle();
        let Ok(raw) = handle.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(h) = raw.as_raw() else {
            return;
        };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        unsafe {
            if IsIconic(hwnd).as_bool()
                || IsZoomed(hwnd).as_bool()
                || GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
            {
                return;
            }
            let dpi = GetDpiForWindow(hwnd);
            if dpi == 0 || (window.scale_factor() - dpi as f32 / 96.).abs() > 0.01 {
                return;
            }
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mut outer = RECT::default();
            if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                .as_bool()
                || GetWindowRect(hwnd, &mut outer).is_err()
            {
                return;
            }
            let r = info.rcWork;
            let client = window.size();
            let client = [client.width as i32, client.height as i32];
            let frame = [
                outer.right - outer.left - client[0],
                outer.bottom - outer.top - client[1],
            ];
            if let Some([w, h]) = self.size([r.left, r.top, r.right, r.bottom], dpi, client, frame)
            {
                window.set_size(slint::PhysicalSize::new(w as u32, h as u32));
                let x = outer.left.clamp(r.left, r.right - w - frame[0]);
                let y = outer.top.clamp(r.top, r.bottom - h - frame[1]);
                window.set_position(slint::PhysicalPosition::new(x, y));
                log::info!(
                    "Settings resized to work area: dpi={dpi}, client={client:?} -> {w}x{h}"
                );
            }
        }
    }
}

#[test]
fn repeated_high_dpi_clamp_restores_original_size() {
    let mut state = WorkArea::default();
    let a = [0, 0, 1920, 1040];
    let b = [-1366, 0, 0, 720];
    assert_eq!(state.size(a, 96, [940, 680], [16, 39]), None);
    for _ in 0..20 {
        assert_eq!(
            state.size(b, 192, [1880, 1360], [32, 78]),
            Some([1334, 642])
        );
        assert_eq!(state.size(b, 192, [1334, 642], [32, 78]), None);
        assert_eq!(state.size(a, 96, [667, 321], [16, 39]), Some([940, 680]));
    }
}

#[test]
fn ignores_compounded_scale_but_respects_user_resize() {
    let mut area = WorkArea::default();
    let work = [0, 0, 3840, 2100];
    assert_eq!(area.size(work, 96, [940, 680], [16, 39]), None);
    assert_eq!(
        area.size(work, 144, [2115, 1530], [24, 58]),
        Some([1410, 1020])
    );
    assert_eq!(area.size(work, 144, [1350, 900], [24, 58]), None);
    assert_eq!(area.size(work, 96, [900, 600], [16, 39]), None);
}
