//! 颜色解析与 alpha 应用（渲染本身已声明式迁入 ui/lyric.slint）

use crate::config::LyricStyleConfig;
use crate::lyric::state::text_alpha;
use slint::Color;

pub fn parse_rrggbb(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.trim();
    if s.len() != 7 || !s.is_ascii() || !s.starts_with('#') {
        return None;
    }
    let r = u8::from_str_radix(&s[1..3], 16).ok()?;
    let g = u8::from_str_radix(&s[3..5], 16).ok()?;
    let b = u8::from_str_radix(&s[5..7], 16).ok()?;
    Some((r, g, b))
}

pub fn color_with_alpha(s: &str, alpha: f32) -> Color {
    let (r, g, b) = parse_rrggbb(s).unwrap_or((255, 255, 255));
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_argb_encoded(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

/// 占位文本 / 当前歌词文本 + 对应透明度。
pub fn current_text_color(style: &LyricStyleConfig, is_placeholder: bool, playing: bool) -> Color {
    color_with_alpha(&style.font_color, text_alpha(is_placeholder, playing))
}

/// Resolve the shared style once for both the settings preview and the native child.
/// Old independent profiles had no outline color. Preserve their contrasting edge.
pub(crate) fn taskbar_style(style: &LyricStyleConfig) -> crate::config::TaskbarFont {
    let mut font = style
        .taskbar_font
        .clone()
        .unwrap_or_else(|| crate::config::TaskbarFont {
            family: style.font_family.clone(),
            bold: style.font_bold,
            color: style.font_color.clone(),
            italic: Some(style.font_italic),
            outline_color: style.font_outline_color.clone(),
            outline_width: if style.font_outline_color.is_some() {
                style.font_outline_width
            } else {
                0
            },
        });
    font.italic.get_or_insert(style.font_italic);
    if font.outline_width > 0 && font.outline_color.is_none() {
        let (r, g, b) = parse_rrggbb(&font.color).unwrap_or((255, 255, 255));
        let light = r as u32 * 3 + g as u32 * 6 + b as u32 > 1275;
        font.outline_color = Some(if light { "#000000" } else { "#ffffff" }.into());
    }
    font
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_bar_inherits_the_complete_desktop_style() {
        let mut style = LyricStyleConfig {
            font_bold: true,
            font_italic: true,
            font_color: "#008899".into(),
            font_outline_color: Some("#aabbcc".into()),
            font_outline_width: 3,
            ..Default::default()
        };
        let bar = taskbar_style(&style);
        assert_eq!(bar.family, style.font_family);
        assert!(bar.bold && bar.italic == Some(true));
        assert_eq!(bar.color, style.font_color);
        assert_eq!(bar.outline_color, style.font_outline_color);
        assert_eq!(bar.outline_width, 3);
        style.font_outline_color = None;
        assert_eq!(taskbar_style(&style).outline_width, 0);
    }

    #[test]
    fn independent_style_preserves_legacy_italic_and_can_disable_outline() {
        let mut style: LyricStyleConfig =
            toml::from_str("font_italic=true\n[taskbar_font]\ncolor='#121212'").unwrap();
        let old = taskbar_style(&style);
        assert_eq!(old.italic, Some(true));
        assert_eq!(old.outline_color.as_deref(), Some("#ffffff"));
        let font = style.taskbar_font.as_mut().unwrap();
        font.italic = Some(false);
        font.outline_width = 0;
        let independent = taskbar_style(&style);
        assert_eq!(independent.italic, Some(false));
        assert_eq!(independent.outline_color, None);
        assert!(style.font_italic);
    }
}
