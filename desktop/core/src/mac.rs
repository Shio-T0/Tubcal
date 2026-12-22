//! What only macOS needs: fonts every Mac has.

use crate::{AppWindow, Theme};
use slint::ComponentHandle;

/// The interface asks for Noto's CJK fonts, which macOS doesn't have. Every Mac has
/// Hiragino, a gothic and a Mincho drawn for Japanese and Latin alike, as Noto's are.
pub fn fonts(window: &AppWindow) {
    let theme = window.global::<Theme>();
    theme.set_sans("Hiragino Sans".into());
    theme.set_serif("Hiragino Mincho ProN".into());
}
