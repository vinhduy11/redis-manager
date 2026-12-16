//! Design tokens from design-system/redis-manager/MASTER.md (dark, dense, slate + green accent).
pub const BG: u32 = 0x0F172A;
pub const CARD: u32 = 0x1B2336;
pub const MUTED: u32 = 0x272F42;
pub const BORDER: u32 = 0x334155;
pub const FG: u32 = 0xF8FAFC;
pub const FG_MUTED: u32 = 0x94A3B8;
pub const ACCENT: u32 = 0x22C55E;
pub const DANGER: u32 = 0xEF4444;
pub const MONO: &str = "Menlo";

/// Badge color per Redis type.
pub fn kind_color(kind: &str) -> u32 {
    match kind {
        "string" => 0x38BDF8,
        "hash" => 0xA78BFA,
        "list" => 0xFBBF24,
        "set" => 0x2DD4BF,
        "zset" => 0xF472B6,
        _ => 0xFB923C, // stream
    }
}
