//! Design tokens: light theme, layout "B" (source list, tree, table, console) with the violet-blue
//! accent of the app icon. Mockup: docs/artifact/2026-12-17-ui-redesign.html.
pub const BG: u32 = 0xFFFFFF; // workspace
pub const CARD: u32 = 0xF8FAFC; // inputs, dialogs
pub const PANEL: u32 = 0xF1F5F9; // source list, toolbars, inactive tabs
pub const MUTED: u32 = 0xEEF2FF; // hover tint
pub const SEL: u32 = 0xE0E7FF; // selected row
pub const SEL_FG: u32 = 0x3730A3;
pub const BORDER: u32 = 0xE2E8F0;
pub const FG: u32 = 0x1E293B;
pub const FG_MUTED: u32 = 0x64748B;
pub const ACCENT: u32 = 0x6366F1;
pub const ACCENT_DARK: u32 = 0x4F46E5;
pub const OK: u32 = 0x22C55E;
pub const DANGER: u32 = 0xDC2626;
pub const DANGER_BG: u32 = 0xFEF2F2;
pub const DANGER_BORDER: u32 = 0xFECACA;
pub const ZEBRA: u32 = 0xF8FAFC;
// console strip: same light surface as the rest of the UI
pub const CON_BG: u32 = 0xF8FAFC;
pub const CON_FIELD: u32 = 0xFFFFFF;
pub const CON_FG: u32 = 0x1E293B;
pub const CON_MUTED: u32 = 0x64748B;
pub const CON_PROMPT: u32 = 0x4F46E5; // commands and the prompt: the accent
pub const CON_ERR: u32 = 0xDC2626;
pub const CON_INT: u32 = 0x0369A1;
pub const CON_STR: u32 = 0x15803D;
pub const MONO: &str = "Menlo";

/// Badge color per Redis type (text; the badge background is the same color, faint).
pub fn kind_color(kind: &str) -> u32 {
    match kind {
        "string" => 0x0369A1,
        "hash" => 0x6D28D9,
        "list" => 0xB45309,
        "set" => 0x0F766E,
        "json" => 0x4D7C0F,
        "zset" => 0xBE185D,
        _ => 0xC2410C, // stream
    }
}
