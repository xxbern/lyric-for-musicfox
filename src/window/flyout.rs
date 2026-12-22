//! Keep queue and playlist requests separate from the high-rate lyric socket.
use serde::Deserialize;
use std::{net::UdpSocket, time::Duration};

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    #[serde(rename = "ID")]
    id: i64,
    title: String,
    artist: String,
}

#[derive(Default, Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct Page {
    items: Vec<Entry>,
    offset: i32,
    current: i32,
    more: bool,
    version: u64,
    error: String,
}

#[derive(Clone, Copy, Default)]
struct Query {
    source: i64,
    offset: i32,
    selection: Option<(i32, i64, u64)>,
}

impl Query {
    fn browse(source: i64) -> Self {
        Self {
            source,
            offset: -1,
            selection: None,
        }
    }

    fn select(source: i64, page: &Page, row: usize) -> Option<Self> {
        let item = page.items.get(row)?;
        Some(if source == -1 {
            Self::browse(item.id)
        } else {
            Self {
                source,
                offset: page.offset,
                selection: Some((page.offset.checked_add(row as i32)?, item.id, page.version)),
            }
        })
    }

    fn send(self, port: u16) -> std::io::Result<Page> {
        let socket = UdpSocket::bind("127.0.0.1:0")?;
        socket.connect((std::net::Ipv4Addr::LOCALHOST, port))?;
        socket.set_read_timeout(Some(Duration::from_secs(if self.source == 0 {
            4
        } else {
            12
        })))?;
        let (index, song, version) = self.selection.unwrap_or_default();
        let request = serde_json::json!({
            "command": if self.selection.is_some() {"select"} else {"browse"},
            "source":self.source,"offset":self.offset,"index":index,"song":song,"version":version
        });
        socket.send(request.to_string().as_bytes())?;
        let mut buf = vec![0; 65536];
        let n = socket.recv(&mut buf)?;
        Ok(serde_json::from_slice(&buf[..n])?)
    }
}

const ROW: f32 = 44.;
impl Page {
    fn next_offset(&self, top: f32, height: f32) -> Option<i32> {
        if self.items.is_empty() || height <= 0. {
            return None;
        }
        if self.offset > 0 && top <= ROW {
            return Some((self.offset - 5).max(0));
        }
        if self.more && top + height + ROW >= self.items.len() as f32 * ROW {
            return Some(self.offset + self.items.len() as i32);
        }
        None
    }

    // Only join contiguous ranges from the same snapshot. IDs may repeat.
    fn extend(&mut self, mut other: Self) -> Option<usize> {
        if self.version != other.version {
            return None;
        }
        let mut added = 0;
        if other.offset == self.offset + self.items.len() as i32 {
            self.more = other.more && !other.items.is_empty();
            self.items.append(&mut other.items);
        } else if other.offset < self.offset
            && other.offset + other.items.len() as i32 == self.offset
        {
            added = other.items.len();
            self.offset = other.offset;
            other.items.append(&mut self.items);
            self.items = other.items;
        } else {
            return None;
        }
        self.current = other.current;
        Some(added)
    }
}

fn clock(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn place(anchor: [i32; 4], work: [i32; 4], dpi: u32, expanded: bool) -> [i32; 4] {
    let px = |v: i32| (v * dpi as i32 + 48) / 96;
    let [l, t, r, b] = work;
    let w = px(380).min(r - l);
    let h = px(if expanded { 552 } else { 274 }).min(b - t);
    let x = (anchor[0] + (anchor[2] - anchor[0] - w) / 2).clamp(l, r - w);
    let y = if opens_below(anchor, work) {
        anchor[3] + px(10)
    } else {
        anchor[1] - h - px(10)
    };
    [x, y.clamp(t, b - h), w, h]
}

fn opens_below(anchor: [i32; 4], work: [i32; 4]) -> bool {
    work[3] - anchor[3] > anchor[1] - work[1]
}

// Both rectangles are screen-space edges, never the requested Slint size.
fn contains([l, t, r, b]: [i32; 4], (x, y): (i32, i32)) -> bool {
    (l..r).contains(&x) && (t..b).contains(&y)
}

fn in_bridge([l, t, r, b]: [i32; 4], anchor: [i32; 4], (x, y): (i32, i32)) -> bool {
    (l.max(anchor[0])..r.min(anchor[2])).contains(&x)
        && ((b..anchor[1]).contains(&y) || (anchor[3]..t).contains(&y))
}

#[cfg(windows)]
pub(super) use native::Hover;

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        command::{send_command, Command},
        context::AppContext,
        services::ServiceHandles,
        Config, FlyoutWindow,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::{ComponentHandle, ModelRc, SharedString};
    use std::{
        sync::{mpsc, Arc},
        time::Instant,
    };
    use windows::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };

    enum Action {
        Button(String),
        Row(usize),
        Adjust(bool, f32),
    }
    struct Panel {
        ui: FlyoutWindow,
        actions: mpsc::Receiver<Action>,
        pending: Option<(Query, mpsc::Receiver<Page>)>,
        page: Page,
        source: i64,
        last_refresh: Option<Instant>,
        shown: bool,
        failed: bool,
    }

    impl Drop for Panel {
        fn drop(&mut self) {
            let _ = self.ui.hide();
        }
    }

    impl Panel {
        fn open(pin: bool) -> Option<Self> {
            let ui = FlyoutWindow::new().ok()?;
            let (tx, actions) = mpsc::channel();
            let buttons = tx.clone();
            ui.on_action(move |key| {
                let _ = buttons.send(Action::Button(key.to_string()));
            });
            let rows = tx.clone();
            ui.on_choose(move |row| {
                let _ = rows.send(Action::Row(row as usize));
            });
            ui.on_adjust(move |volume, v| {
                let _ = tx.send(Action::Adjust(volume, v));
            });
            ui.set_pinned(pin);
            Some(Self {
                ui,
                actions,
                pending: None,
                page: Page::default(),
                source: 0,
                last_refresh: None,
                shown: false,
                failed: false,
            })
        }

        fn request(&mut self, query: Query, port: u16) {
            // A slow library read must not block switching back to the queue.
            // Do not interrupt an in-flight playback mutation.
            if self.pending.as_ref().is_some_and(|(q, _)| {
                q.selection.is_some()
                    || (query.selection.is_none()
                        && q.source == query.source
                        && q.offset == query.offset)
            }) {
                return;
            }
            let (tx, rx) = mpsc::channel();
            self.pending = Some((query, rx));
            self.ui.set_library(query.source != 0);
            self.failed = false;
            if query.offset < 0 {
                self.source = query.source;
                self.page = Page::default();
                self.ui.set_rows(ModelRc::default());
                self.ui.set_scroll_y(0.);
            }
            self.ui.set_message(
                if query.selection.is_some() {
                    "正在切歌…"
                } else {
                    "加载中…"
                }
                .into(),
            );
            std::thread::spawn(move || {
                let page = query.send(port).unwrap_or_else(|_| Page {
                    error: "列表无响应，请使用配套的 musicfox.exe".into(),
                    ..Default::default()
                });
                let _ = tx.send(page);
            });
        }

        fn update(
            &mut self,
            ctx: &Arc<AppContext>,
            services: &ServiceHandles,
            config: &Config,
        ) -> bool {
            let ui = self.ui.clone_strong();
            let port = config.system.send_port;
            let state = ctx.state.read().unwrap_or_else(|p| p.into_inner()).clone();
            let online = state
                .updated
                .is_some_and(|t| t.elapsed() < Duration::from_secs(4));
            if self
                .last_refresh
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
            {
                self.last_refresh = Some(Instant::now());
                if let Ok(s) = UdpSocket::bind("127.0.0.1:0") {
                    let _ = s.send_to(
                        br#"{"command":"refresh"}"#,
                        (std::net::Ipv4Addr::LOCALHOST, port),
                    );
                }
            }
            ui.set_online(online);
            ui.set_can_list(config.window.flyout.list);
            if !config.window.flyout.list {
                ui.set_expanded(false);
            }
            if online
                && ui.get_expanded()
                && self.source == 0
                && !state.song_name.is_empty()
                && ui.get_song().as_str() != state.song_name
            {
                self.request(Query::browse(0), port);
            }
            ui.set_song(if !online || state.song_name.is_empty() {
                "MusicFox".into()
            } else {
                state.song_name.as_str().into()
            });
            ui.set_artist(if online {
                state.song_artist.as_str().into()
            } else {
                "未连接播放器".into()
            });
            ui.set_lyric(if !online {
                "等待播放".into()
            } else if state.current_line.is_placeholder {
                "暂无歌词".into()
            } else {
                state
                    .current_line
                    .text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .into()
            });
            ui.set_next_line(if online {
                state
                    .next_line
                    .text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .into()
            } else {
                SharedString::default()
            });
            ui.set_playing(state.playing);
            ui.set_liked(state.favorite);
            ui.set_elapsed(clock(state.time_ms).into());
            ui.set_total(clock(state.duration_ms).into());
            ui.set_progress(state.time_ms as f32 / state.duration_ms.max(1) as f32);
            ui.set_volume(state.volume as f32 / 100.);
            while let Ok(action) = self.actions.try_recv() {
                let command = match action {
                    Action::Button(key) => match key.as_str() {
                        "close" => return false,
                        "launch" => {
                            services.wt.toggle(&config.wt);
                            continue;
                        }
                        "previous" => Command::Previous,
                        "next" => Command::Next,
                        "toggle" => Command::Toggle,
                        "like" => Command::Like,
                        "list" => {
                            ui.set_expanded(!ui.get_expanded());
                            if ui.get_expanded() {
                                self.request(Query::browse(0), port)
                            }
                            continue;
                        }
                        "queue" => {
                            self.request(Query::browse(0), port);
                            continue;
                        }
                        "library" => {
                            self.request(Query::browse(-1), port);
                            continue;
                        }
                        _ => continue,
                    },
                    Action::Row(i) => {
                        if let Some(query) = Query::select(self.source, &self.page, i) {
                            self.request(query, port)
                        }
                        continue;
                    }
                    Action::Adjust(true, v) => Command::Volume {
                        level: (v * 100.).round() as i32,
                    },
                    Action::Adjust(false, v) if state.duration_ms > 0 => Command::Seek {
                        position_ms: (v as f64 * state.duration_ms as f64) as i64,
                    },
                    _ => continue,
                };
                if online {
                    let _ = send_command(&command, port);
                }
            }
            if let Some((query, page)) = self
                .pending
                .as_ref()
                .and_then(|(q, rx)| rx.try_recv().ok().map(|page| (*q, page)))
            {
                self.pending = None;
                if !page.error.is_empty() {
                    self.failed = true;
                    ui.set_message(if self.page.items.is_empty() || query.selection.is_some() {
                        page.error.into()
                    } else {
                        "加载失败，点击左侧标签重试".into()
                    });
                    return true;
                }
                let y = if query.selection.is_some() || query.offset < 0 {
                    if query.selection.is_some() {
                        self.source = 0;
                    }
                    self.page = page;
                    let height = ui.get_view_height().max(ROW);
                    let top =
                        (self.page.current - self.page.offset) as f32 * ROW - (height - ROW) / 2.;
                    -top.clamp(0., (self.page.items.len() as f32 * ROW - height).max(0.))
                } else {
                    let Some(added) = self.page.extend(page) else {
                        self.request(Query::browse(self.source), port);
                        return true;
                    };
                    ui.get_scroll_y() - added as f32 * ROW
                };
                let page = &self.page;
                ui.set_library(self.source != 0);
                ui.set_current(page.current.saturating_sub(page.offset));
                ui.set_message(
                    if page.items.is_empty() {
                        if self.source == 0 {
                            "播放清单为空，请先在 MusicFox 播放歌曲"
                        } else {
                            "歌单为空"
                        }
                    } else if !page.more && page.offset == 0 {
                        "已全部加载"
                    } else {
                        ""
                    }
                    .into(),
                );
                let rows: Vec<SharedString> = page
                    .items
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        format!(
                            "{:02}    {}    {}",
                            page.offset as i64 + i as i64 + 1,
                            e.title,
                            e.artist
                        )
                        .into()
                    })
                    .collect();
                ui.set_rows(ModelRc::new(slint::VecModel::from(rows)));
                ui.set_scroll_y(y);
            } else if ui.get_expanded() && self.pending.is_none() && !self.failed {
                if let Some(offset) = self
                    .page
                    .next_offset(-ui.get_scroll_y(), ui.get_view_height())
                {
                    self.request(
                        Query {
                            source: self.source,
                            offset,
                            selection: None,
                        },
                        port,
                    );
                }
            }
            true
        }

        fn handle(&self) -> Option<HWND> {
            let handle = self.ui.window().window_handle();
            let RawWindowHandle::Win32(win) = handle.window_handle().ok()?.as_raw() else {
                return None;
            };
            Some(HWND(win.hwnd.get() as *mut _))
        }

        fn position(&mut self, hwnd: HWND, anchor: [i32; 4]) {
            unsafe {
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                    .as_bool()
                {
                    return;
                }
                let r = info.rcWork;
                let work = [r.left, r.top, r.right, r.bottom];
                let dpi = GetDpiForWindow(hwnd);
                if dpi == 0 || r.right <= r.left || r.bottom <= r.top {
                    return;
                }
                let [x, y, w, h] = place(anchor, work, dpi, self.ui.get_expanded());
                self.ui.set_list_below(opens_below(anchor, work));
                // Slint may only create the HWND on show. Never request a physical
                // resize from both winit and Win32 before mapping the window.
                if !self.shown {
                    self.ui
                        .window()
                        .set_position(slint::PhysicalPosition::new(x, y));
                    if let Some(win) = self.handle() {
                        set_tool_style(win);
                    }
                    if self.ui.show().is_err() {
                        return;
                    }
                    self.shown = true;
                }
                let Some(win) = self.handle() else { return };
                set_tool_style(win);
                if screen_rect(win) != Some([x, y, x + w, y + h]) {
                    let _ = SetWindowPos(win, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
                }
            }
        }
    }

    fn set_tool_style(win: HWND) {
        unsafe {
            let ex = GetWindowLongPtrW(win, GWL_EXSTYLE);
            let desired = (ex | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize)
                & !(WS_EX_APPWINDOW.0 as isize);
            if ex != desired {
                SetWindowLongPtrW(win, GWL_EXSTYLE, desired);
            }
        }
    }

    fn screen_rect(win: HWND) -> Option<[i32; 4]> {
        if win.is_invalid() {
            return None;
        }
        let mut r = RECT::default();
        unsafe { GetWindowRect(win, &mut r) }.ok()?;
        (r.left < r.right && r.top < r.bottom).then_some([r.left, r.top, r.right, r.bottom])
    }

    #[derive(Default)]
    pub(in crate::window) struct Hover {
        panel: Option<Panel>,
        entered: Option<Instant>,
        left: Option<Instant>,
        last: Option<Instant>,
    }
    impl Hover {
        pub(in crate::window) fn tick(
            &mut self,
            hwnd: HWND,
            ctx: &Arc<AppContext>,
            services: &ServiceHandles,
            config: &Config,
        ) {
            if self
                .last
                .is_some_and(|last| last.elapsed() < Duration::from_millis(40))
            {
                return;
            }
            self.last = Some(Instant::now());
            let prefs = &config.window.flyout;
            if !prefs.hover {
                *self = Self::default();
                return;
            }
            let Some(cursor) = crate::platform::current().cursor_position() else {
                return;
            };
            let anchor = screen_rect(hwnd);
            let over = anchor.is_some_and(|r| contains(r, cursor));
            if !over {
                self.entered = None
            }
            if self.panel.is_none()
                && over
                && self.entered.get_or_insert_with(Instant::now).elapsed()
                    >= Duration::from_millis(prefs.open_ms as u64)
            {
                self.panel = Panel::open(prefs.pin);
                self.left = None;
            }
            let Some(panel) = &mut self.panel else { return };
            // A taskbar re-layout may briefly remove the child. Keep a
            // hovered or pinned panel usable throughout this transition.
            let bounds = panel.handle().and_then(screen_rect);
            let inside = bounds.is_some_and(|r| contains(r, cursor));
            let crossing = bounds
                .zip(anchor)
                .is_some_and(|(r, a)| in_bridge(r, a, cursor));
            if over || inside || crossing || panel.ui.get_pinned() || panel.ui.get_dragging() {
                self.left = None
            } else if self.left.get_or_insert_with(Instant::now).elapsed()
                >= Duration::from_millis(prefs.close_ms as u64)
            {
                self.panel = None;
                return;
            }
            if !panel.update(ctx, services, config) {
                self.panel = None;
                return;
            }
            if let Some(anchor) = anchor {
                panel.position(hwnd, anchor);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scroll_keeps_duplicate_tracks_and_absolute_indices() {
        let chunk = |offset| Page {
            offset,
            current: 7,
            more: offset < 10,
            version: 9,
            items: (0..5)
                .map(|_| Entry {
                    id: 11,
                    title: String::new(),
                    artist: String::new(),
                })
                .collect(),
            ..Default::default()
        };
        let mut page = chunk(5);
        assert_eq!(page.next_offset(0., 226.), Some(0));
        assert_eq!(page.extend(chunk(0)), Some(5));
        assert_eq!(page.next_offset(0., 226.), None);
        assert_eq!(page.next_offset(210., 226.), Some(10));
        assert_eq!(
            page.extend(Page {
                version: 8,
                ..chunk(10)
            }),
            None
        );
        assert_eq!(page.extend(chunk(10)), Some(0));
        assert_eq!(page.next_offset(440., 226.), None);
        assert_eq!(
            Query::select(0, &page, 12).unwrap().selection,
            Some((12, 11, 9))
        );
    }
    #[test]
    fn fit_high_dpi_and_negative_origin() {
        assert_eq!(
            place([-500, 1020, -100, 1080], [-1920, 0, 0, 1020], 192, true),
            [-760, 0, 760, 1020]
        );
        assert_eq!(
            place([10, 0, 400, 40], [0, 40, 1920, 1080], 96, false),
            [15, 50, 380, 274]
        );
        assert_eq!(clock(97000), "01:37");
    }
    #[test]
    fn opening_list_keeps_controls_at_the_same_screen_position() {
        let top = [100, 0, 600, 60];
        let work = [0, 60, 1920, 1080];
        let mini = place(top, work, 120, false);
        let list = place(top, work, 120, true);
        assert_eq!(mini, [112, 73, 475, 343]);
        assert_eq!(mini[1], list[1]);
        assert_eq!(list[3], 690);
        let bottom = [100, 1020, 600, 1080];
        let work = [0, 0, 1920, 1020];
        let mini = place(bottom, work, 120, false);
        let list = place(bottom, work, 120, true);
        assert_eq!(mini[1] + mini[3], list[1] + list[3]);
    }

    #[test]
    fn real_bottom_row_and_gap_keep_popup_open() {
        let rect = [77, 73, 671, 501];
        assert!(contains(rect, (614, 439)));
        assert!(!contains(rect, (671, 439)));
        assert!(in_bridge(rect, [100, 0, 600, 60], (330, 68)));
        assert!(in_bridge(rect, [100, 515, 600, 575], (330, 510)));
        assert!(!in_bridge(rect, [100, 515, 600, 575], (50, 510)));
    }

    #[test]
    fn loopback_browse_and_select() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let port = server.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            for action in ["browse", "select"] {
                let mut buf = [0; 1024];
                let (n, addr) = server.recv_from(&mut buf).unwrap();
                let cmd: serde_json::Value = serde_json::from_slice(&buf[..n]).unwrap();
                assert_eq!(cmd["command"], action);
                if action == "select" {
                    assert_eq!(cmd["song"], 21);
                    assert_eq!(cmd["index"], 6);
                    assert_eq!(cmd["version"], 123);
                }
                server.send_to(br#"{"Items":[{"ID":21,"Title":"A","Artist":"B"},{"ID":21,"Title":"A","Artist":"B"}],"Offset":5,"Current":5,"More":true,"Version":123,"Error":""}"#,addr).unwrap();
            }
        });
        let page = Query::browse(0).send(port).unwrap();
        assert!(page.more && page.error.is_empty());
        assert_eq!(page.current, 5);
        assert_eq!((&*page.items[1].title, &*page.items[1].artist), ("A", "B"));
        Query::select(0, &page, 1).unwrap().send(port).unwrap();
        handle.join().unwrap();
    }
    #[test]
    fn chosen_row_carries_queue_identity() {
        let page:Page=serde_json::from_str(r#"{"Items":[{"ID":12,"Title":"歌曲","Artist":"歌手"}],"Version":42,"Offset":5,"Current":5,"Error":"","More":true}"#).unwrap();
        assert_eq!(
            Query::select(0, &page, 0).unwrap().selection,
            Some((5, 12, 42))
        );
        assert_eq!(Query::select(-1, &page, 0).unwrap().source, 12);
        assert!(Query::select(0, &page, 1).is_none());
    }
}
