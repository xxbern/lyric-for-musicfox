//! Windows Terminal (WT) 托管服务：启动、样式改造、透明显隐切换与最小化拦截。

use crate::config::WtConfig;
use crate::context::AppContext;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ATTACH_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct WtService {
    ctx: Arc<AppContext>,
    last_toggle: Rc<Cell<Option<Instant>>>,
    launching: Rc<Cell<bool>>,
}

impl WtService {
    pub fn new(ctx: Arc<AppContext>) -> Self {
        Self {
            ctx,
            last_toggle: Rc::default(),
            launching: Rc::default(),
        }
    }

    /// 在 Slint 消息循环上调用，保证 WinEvent 钩子所属线程持续处理消息。
    pub fn toggle(&self, config: &WtConfig) {
        if self.launching.get()
            || self
                .last_toggle
                .get()
                .is_some_and(|t| t.elapsed() < Duration::from_millis(400))
        {
            return;
        }
        self.last_toggle.set(Some(Instant::now()));

        // 动态读取磁盘最新配置，确保拿到用户在设置界面最新保存的路径
        let current_cfg = crate::services::config::ConfigService::load_or_default()
            .unwrap_or_else(|_| self.ctx.get_config());
        let effective_config = if !current_cfg.wt.musicfox_path.is_empty() {
            &current_cfg.wt
        } else {
            config
        };

        if effective_config.title.trim().is_empty() {
            Self::report_error("请在 config.toml 中为 wt.title 设置非空的专用窗口标题。".into());
            return;
        }
        if let Some(hwnd) = crate::platform::current().find_wt_window(&effective_config.title) {
            let hidden = crate::platform::current().is_wt_hidden(hwnd);
            Self::attach(hwnd, effective_config.title.clone());
            if hidden {
                crate::platform::current().set_wt_alpha(hwnd, 255);
                crate::platform::current().activate_wt(hwnd);
            } else {
                crate::platform::current().set_wt_alpha(hwnd, 0);
            }
        } else {
            // 校验 musicfox 可执行文件有效性
            if let Err(err) =
                crate::settings::validate::validate_musicfox_path(&effective_config.musicfox_path)
            {
                log::warn!("Cannot launch WT: musicfox executable invalid: {err}");
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--settings").spawn();
                }
                let desc = format!("无法启动 go-musicfox：{err}。\n\n已为您自动打开设置界面，请在设置中指定正确的 musicfox.exe 路径。");
                std::thread::spawn(move || {
                    rfd::MessageDialog::new()
                        .set_title("go-musicfox 未找到")
                        .set_description(&desc)
                        .set_level(rfd::MessageLevel::Warning)
                        .set_buttons(rfd::MessageButtons::Ok)
                        .show();
                });
                return;
            }

            // 智能推导工作目录：优先使用 musicfox.exe 所在的父目录
            let musicfox_path_buf = std::path::PathBuf::from(&effective_config.musicfox_path);
            let app_dir = if let Some(parent) = musicfox_path_buf.parent() {
                if parent.exists() {
                    parent.to_string_lossy().to_string()
                } else {
                    effective_config.app_dir.clone()
                }
            } else {
                effective_config.app_dir.clone()
            };

            log::info!(
                "Launching WT: path={}, dir={}, title={}",
                effective_config.musicfox_path,
                app_dir,
                effective_config.title
            );

            if let Err(e) = crate::platform::current().launch_wt(
                &app_dir,
                &effective_config.title,
                &effective_config.musicfox_path,
            ) {
                Self::report_error(format!(
                    "无法启动 wt.exe（{e}）。请检查 Windows Terminal 安装和应用执行别名。"
                ));
                return;
            }

            self.launching.set(true);
            self.wait_for_window(
                effective_config.title.clone(),
                Instant::now() + ATTACH_TIMEOUT,
            );
        }
    }

    fn report_error(message: String) {
        log::warn!("{message}");
        std::thread::spawn(move || {
            rfd::MessageDialog::new()
                .set_title("Windows Terminal")
                .set_description(&message)
                .set_level(rfd::MessageLevel::Warning)
                .show();
        });
    }

    fn attach(hwnd: crate::platform::WindowHandle, title: String) {
        let platform = crate::platform::current();
        platform.apply_wt_hosted_style(hwnd);
        platform.install_wt_minimize_hook(title);
    }

    fn wait_for_window(&self, title: String, deadline: Instant) {
        let service = self.clone();
        slint::Timer::single_shot(Duration::from_millis(200), move || {
            let platform = crate::platform::current();
            if let Some(hwnd) = platform.find_wt_window(&title) {
                Self::attach(hwnd, title);
                platform.set_wt_alpha(hwnd, 255);
                platform.activate_wt(hwnd);
            } else if Instant::now() < deadline {
                service.wait_for_window(title, deadline);
                return;
            } else {
                Self::report_error(format!("已调用 wt.exe，等待窗口「{title}」超时。请检查终端标题设置和 musicfox.exe 是否能正常启动。"));
            }
            service.launching.set(false);
        });
    }

    /// 重启后接管原窗口，保留原来的透明度和焦点。
    pub fn init_delayed_check(&self, config: WtConfig) {
        slint::Timer::single_shot(Duration::from_secs(1), move || {
            if let Some(hwnd) = crate::platform::current().find_wt_window(&config.title) {
                Self::attach(hwnd, config.title);
            }
        });
    }

    /// 主进程退出时清理钩子并通知关闭 WT 窗口
    pub fn shutdown(&self, title: &str) {
        crate::platform::current().shutdown_wt(title);
    }
}

#[cfg(any(windows, test))]
pub(crate) fn terminal_command(dir: &str, title: &str, player: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new("wt.exe");
    cmd.args([
        "-w",
        "new",
        "new-tab",
        "-d",
        dir,
        "--title",
        title,
        "--suppressApplicationTitle",
        player,
    ]);
    cmd
}

#[cfg(any(windows, test))]
pub(crate) fn matches_title(actual: &str, target: &str) -> bool {
    !target.trim().is_empty()
        && (actual == target
            || actual.strip_suffix(target).is_some_and(|prefix| {
                // 提权窗口可能带有本地化的管理员前缀。
                prefix.trim_end().ends_with([':', '：'])
            }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_pins_title_and_preserves_paths() {
        let dir = r"C:\节目 单";
        let player = r"C:\节目 单\musicfox.exe";
        let cmd = terminal_command(dir, "My Fox", player);
        assert_eq!(cmd.get_program(), "wt.exe");
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                "-w",
                "new",
                "new-tab",
                "-d",
                dir,
                "--title",
                "My Fox",
                "--suppressApplicationTitle",
                player,
            ]
        );
    }

    #[test]
    fn window_match_rejects_partial_or_empty_titles() {
        assert!(matches_title("My Fox", "My Fox"));
        assert!(matches_title("管理员: My Fox", "My Fox"));
        assert!(!matches_title("Other My Fox", "My Fox"));
        assert!(!matches_title("My Fox 2", "My Fox"));
        assert!(!matches_title("", ""));
    }
}
