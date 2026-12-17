mod commands;
mod connections;
mod key_tree;
mod memory;
mod redis_client;
mod settings;
mod transfer;
mod text_edit;
mod theme;

use commands::Action;
use gpui::{
    div, point, prelude::*, px, rgb, size, AnyElement, App, Application, Bounds, Context, Div, MouseButton, MouseDownEvent, Pixels, Point,
    FocusHandle, KeyDownEvent, SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use std::collections::{HashMap, HashSet};
use text_edit::Edit;
use theme::*;

/// Height of one line of text in an input (used to map a click to a line).
const LINE_H: f32 = 18.0;
const MAX_CONSOLE_LINES: usize = 500;
const MAX_HISTORY: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Focus {
    None,
    Search,
    Console,
    Prompt,
    NewKeyName,
    NewKeyA,
    NewKeyB,
    NewKeyTtl,
    Confirm,
    KeyTtl,
    KeyValue,
    SetDelim,
    SetMax,
}

#[derive(Clone, Copy, PartialEq)]
enum PromptKind {
    Act(Action),
    NewConnection,
    EditConnection(usize),
    NameConnection(usize),
    ImportKeys,
    ImportCmds,
}

impl PromptKind {
    fn is_connection(self) -> bool {
        matches!(self, PromptKind::NewConnection | PromptKind::EditConnection(_) | PromptKind::NameConnection(_) | PromptKind::ImportKeys | PromptKind::ImportCmds)
    }
}

/// One line of console output; `Cmd` is the echoed command.
#[derive(Clone)]
enum ConsoleLine {
    Cmd(String),
    Out(String),
    Err(String),
}

impl ConsoleLine {
    /// Colored by what the reply is: errors red, integers blue, nil/empty grey, strings green.
    fn color(&self) -> u32 {
        match self {
            ConsoleLine::Cmd(_) => CON_PROMPT,
            ConsoleLine::Err(_) => CON_ERR,
            ConsoleLine::Out(t) => {
                let body = t.trim_start().trim_start_matches(|c: char| c.is_ascii_digit() || c == ')' || c == ' ');
                if body.starts_with("(integer)") {
                    CON_INT
                } else if body.starts_with("(nil)") || body.starts_with("(empty)") || body.starts_with('…') {
                    CON_MUTED
                } else if body.starts_with('"') {
                    CON_STR
                } else {
                    CON_FG
                }
            }
        }
    }
}

/// A dangerous action that needs the user to type a word before it runs.
struct Confirm {
    title: String,
    body: String,
    word: &'static str,
    typed: String,
    action: ConfirmAction,
}

#[derive(Clone, Copy)]
enum ConfirmAction {
    FlushDb(u32),
}

/// What the main area shows when no key is open.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Info,
    Slow,
    Memory,
    Settings,
    History,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Info => "Info",
            Page::Slow => "◷ Slow Query",
            Page::Memory => "▦ Memory",
            Page::Settings => "⚙ Settings",
            Page::History => "↺ History",
        }
    }
}

/// `HH:MM:SS` (UTC) of a Unix time in seconds.
fn hhmmss(epoch: i64) -> String {
    let s = epoch.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `~/…` → the home folder.
fn expand_home(p: &str) -> std::path::PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => std::path::PathBuf::from(h).join(rest),
        _ => std::path::PathBuf::from(p),
    }
}

/// State of the New key dialog: a type, a name and one or two value inputs.
#[derive(Default)]
struct NewKeyForm {
    kind: usize, // index into commands::KEY_TYPES
    name: String,
    a: String,
    b: String,
    ttl: String,
}

/// What a right-click menu was opened on.
#[derive(Clone, PartialEq)]
enum MenuTarget {
    Conn(usize),
    ConnColor(usize),
    Key(String),
    Db(u32),
    Dbs,
}

struct Root {
    fh: FocusHandle,
    settings: settings::Settings,
    page: Page,
    /// Special pages open as tabs next to the key tabs (the Info page is always there).
    extra: Vec<Page>,
    slow: Vec<redis_client::SlowEntry>,
    mem: Option<memory::Report>,
    set_delim: String,
    set_max: String,
    /// Write operations done in this session: (HH:MM:SS UTC, command, result).
    ops: Vec<(String, String, String)>,
    /// The value editor shows a read-only hex dump instead of the text.
    hex: bool,
    urls: Vec<String>,
    /// Name and color mark of each connection (same order as `urls`).
    meta: Vec<connections::Meta>,
    confirm: Option<Confirm>,
    cur: usize,
    con: Option<redis::Connection>,
    status: String,
    keys: Vec<String>,
    kinds: HashMap<String, String>,
    details: HashMap<String, redis_client::KeyInfo>,
    open: Vec<String>,
    active: Option<String>,
    expanded: HashSet<String>,
    console: bool,
    search: String,
    console_in: String,
    console_out: Vec<ConsoleLine>,
    console_scroll: gpui::ScrollHandle,
    /// Commands typed so far (oldest first) and the entry shown by ↑/↓ (`None` = a fresh line).
    history: Vec<String>,
    hist_pos: Option<usize>,
    /// Height of the console body in px (drag the handle above it to resize) and the active drag (start y, start height).
    console_h: f32,
    drag: Option<(f32, f32)>,
    /// Where each text field was last painted, and the field whose text is being selected with the mouse.
    field_bounds: std::rc::Rc<std::cell::RefCell<HashMap<Focus, Bounds<Pixels>>>>,
    drag_sel: Option<Focus>,
    prompt: Option<(PromptKind, String)>,
    confirm_delete: bool,
    focus: Focus,
    menu: Option<(Point<Pixels>, MenuTarget)>,
    newkey: Option<NewKeyForm>,
    /// Caret (char index) in the focused field; `None` = at the end. Reset whenever the focus changes.
    caret: Option<usize>,
    /// The other end of the selection in the focused field (`None` = nothing selected).
    anchor: Option<usize>,
    /// Shift is held: the next caret move extends the selection.
    extend: bool,
    /// Every database of the server with its key count, and the selected one.
    dbs: Vec<(u32, usize)>,
    db: u32,
    /// Inline editors of the open key: its TTL and (string / json) its whole value.
    ttl_edit: String,
    value_edit: String,
    /// Fields of INFO for the connection page (shown when no key is open).
    info: Vec<(String, String)>,
    /// Keys ticked for a bulk delete (Cmd/Ctrl+click, Shift+click for a range, Cmd/Ctrl+A for all).
    sel: HashSet<String>,
    sel_anchor: Option<String>,
    confirm_bulk: bool,
    /// Cached folder tree of `keys` (rebuilt only when the key list changes).
    tree: key_tree::Node,
}

fn badge(kind: &str) -> impl IntoElement {
    let c = kind_color(kind);
    div()
        .w(px(46.))
        .py(px(2.))
        .rounded(px(5.))
        .text_size(px(10.))
        .text_center()
        .font_family(MONO)
        .text_color(rgb(c))
        .bg(gpui::rgba((c << 8) | 0x24))
        .child(kind.to_string())
}

/// Primary (`ACCENT`) is filled, `DANGER` is a red outline, anything else is a neutral outline.
fn btn(id: &'static str, label: &'static str, color: u32) -> Stateful<Div> {
    let base = div().id(id).cursor_pointer().px_2().py_1().rounded_md().text_size(px(12.)).child(label);
    if color == ACCENT {
        base.bg(rgb(ACCENT)).text_color(rgb(0xFFFFFF)).hover(|d| d.bg(rgb(ACCENT_DARK)))
    } else if color == DANGER {
        base.bg(rgb(DANGER_BG)).text_color(rgb(DANGER)).border_1().border_color(rgb(DANGER_BORDER)).hover(|d| d.bg(rgb(DANGER_BORDER)))
    } else {
        base.bg(rgb(BG)).text_color(rgb(FG)).border_1().border_color(rgb(BORDER)).hover(|d| d.bg(rgb(MUTED)))
    }
}

fn meta(label: &'static str, value: String) -> impl IntoElement {
    div()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(label))
        .child(div().text_size(px(12.)).font_family(MONO).child(value))
}

/// 7 → `7B`, 2048 → `2.0KB`, 3 MiB → `3.0MB`.
fn format_bytes(n: i64) -> String {
    match n {
        0..=1023 => format!("{n}B"),
        1024..=1_048_575 => format!("{:.1}KB", n as f64 / 1024.0),
        _ => format!("{:.1}MB", n as f64 / 1_048_576.0),
    }
}

/// A text field drawn as a box. When focused, a thin caret bar is drawn at `caret` (a char index,
/// `None` = end). The bar is a 1.5 px element, not a character, so the text does not shift when it moves.
fn field(text: &str, placeholder: &str, focused: bool, cur: Cursor) -> Div {
    let empty = text.is_empty();
    let base = div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(if focused { ACCENT } else { BORDER }))
        .text_size(px(12.))
        .font_family(MONO)
        .text_color(rgb(if empty && !focused { FG_MUTED } else { FG }));
    if !focused {
        return base.child(if empty { placeholder.to_string() } else { text.to_string() });
    }
    let len = text.chars().count();
    let at = cur.caret.unwrap_or(usize::MAX).min(len);
    let sel = cur.anchor.map(|a| a.min(len)).filter(|a| *a != at).map(|a| (a.min(at), a.max(at)));
    let chars: Vec<char> = text.chars().collect();
    let seg = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    let mut off = 0usize; // char offset of the start of the current line
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let n = line.chars().count();
        let row = div().min_h(px(LINE_H)).line_height(px(LINE_H));
        lines.push(if let Some((s, e)) = sel {
            // selected part of this line (the newline itself is not drawn)
            let (ls, le) = (s.max(off).min(off + n), e.max(off).min(off + n));
            if ls < le {
                let mut r = row.flex().flex_wrap().items_center();
                if ls > off {
                    r = r.child(seg(off, ls));
                }
                r = r.child(div().bg(rgb(SEL)).text_color(rgb(SEL_FG)).child(seg(ls, le)));
                if le < off + n {
                    r = r.child(seg(le, off + n));
                }
                r
            } else {
                row.child(line.to_string())
            }
        } else if at >= off && at <= off + n {
            // the caret is on this line
            let col = at - off;
            let mut r = row.flex().flex_wrap().items_center();
            if col > 0 {
                r = r.child(seg(off, off + col));
            }
            r = r.child(div().w(px(1.5)).h(px(15.)).bg(rgb(ACCENT)));
            if col < n {
                r = r.child(seg(off + col, off + n));
            }
            r
        } else {
            row.child(line.to_string())
        });
        off += n + 1;
    }
    base.children(lines)
}

/// Where the caret is in a field (`None` = at the end) and the other end of the selection, if any.
#[derive(Clone, Copy, Default)]
struct Cursor {
    caret: Option<usize>,
    anchor: Option<usize>,
}

impl Root {
    fn new(cx: &mut Context<Self>) -> Self {
        let (urls, meta) = connections::load();
        let mut r = Root {
            fh: cx.focus_handle(),
            settings: settings::load(),
            page: Page::Info,
            extra: vec![],
            slow: vec![],
            mem: None,
            set_delim: String::new(),
            set_max: String::new(),
            ops: vec![],
            hex: false,
            urls,
            meta,
            confirm: None,
            cur: 0,
            con: None,
            status: String::new(),
            keys: vec![],
            kinds: HashMap::new(),
            details: HashMap::new(),
            open: vec![],
            active: None,
            expanded: HashSet::new(),
            console: true,
            search: String::new(),
            console_in: String::new(),
            console_out: vec![],
            console_scroll: gpui::ScrollHandle::new(),
            history: vec![],
            hist_pos: None,
            console_h: 200.0,
            drag: None,
            field_bounds: Default::default(),
            drag_sel: None,
            prompt: None,
            confirm_delete: false,
            focus: Focus::None,
            menu: None,
            newkey: None,
            caret: None,
            anchor: None,
            extend: false,
            dbs: vec![],
            db: 0,
            info: vec![],
            ttl_edit: String::new(),
            value_edit: String::new(),
            sel: HashSet::new(),
            sel_anchor: None,
            confirm_bulk: false,
            tree: key_tree::Node::default(),
        };
        r.connect(0);
        r
    }

    /// Pattern sent to SCAN: plain text means "contains", glob characters are used as typed.
    fn pattern(&self) -> String {
        let s = self.search.trim();
        if s.is_empty() {
            "*".into()
        } else if s.contains(['*', '?', '[']) {
            s.to_string()
        } else {
            format!("*{s}*")
        }
    }

    // ponytail: connect/scan/read run on the UI thread; move to a background task if it feels slow.
    fn connect(&mut self, idx: usize) {
        self.cur = idx;
        self.clear_selection();
        self.db = redis_client::url_db(&self.urls[idx]);
        self.dbs.clear();
        self.info.clear();
        self.con = None;
        self.open.clear();
        self.active = None;
        self.details.clear();
        self.prompt = None;
        self.confirm_delete = false;
        match redis_client::connect(&self.urls[idx]) {
            Ok(c) => {
                self.con = Some(c);
                self.reload_keys();
            }
            Err(e) => {
                self.keys.clear();
                self.kinds.clear();
                self.tree = key_tree::Node::default();
                self.status = format!("connection failed: {e}");
            }
        }
    }

    fn reload_keys(&mut self) {
        let pat = self.pattern();
        let Some(c) = self.con.as_mut() else { return };
        match redis_client::scan(c, &pat, self.settings.max_keys).and_then(|(keys, partial)| Ok((redis_client::kinds(c, &keys)?, keys, partial))) {
            Ok((kinds, keys, partial)) => {
                self.status = if partial { format!("{} keys (partial, narrow the search)", keys.len()) } else { format!("{} keys", keys.len()) };
                self.kinds = keys.iter().cloned().zip(kinds).collect();
                self.tree = key_tree::build(keys.iter().map(|k| k.as_str()), &self.settings.delimiter);
                self.keys = keys;
            }
            Err(e) => self.status = format!("scan failed: {e}"),
        }
        if let Ok(d) = redis_client::databases(c) {
            self.dbs = d;
        }
        if let Ok(i) = redis_client::server_info(c) {
            self.info = i;
        }
    }

    /// Re-reads the key counts of every database (cheap: one INFO call).
    fn refresh_counts(&mut self) {
        if let Some(c) = self.con.as_mut() {
            match redis_client::databases(c) {
                Ok(d) => self.dbs = d,
                Err(e) => self.status = format!("cannot read the databases: {e}"),
            }
        }
    }

    /// Reload for the current database: key list, counts and every open key.
    fn reload_current_db(&mut self) {
        self.reload_keys();
        for k in self.open.clone() {
            self.load_details(&k);
        }
        self.status = format!("reloaded · {}", self.status);
    }

    fn clear_selection(&mut self) {
        self.sel.clear();
        self.sel_anchor = None;
        self.confirm_bulk = false;
    }

    /// Keys in the order they appear in the tree (what Shift+click ranges over).
    fn visible_keys(&self) -> Vec<String> {
        key_tree::flatten(&self.tree, &self.settings.delimiter, &self.expanded).into_iter().filter_map(|r| r.key).collect()
    }

    fn toggle_all(&mut self, keys: Vec<String>) {
        if keys.iter().all(|k| self.sel.contains(k)) {
            for k in &keys {
                self.sel.remove(k);
            }
        } else {
            self.sel.extend(keys);
        }
        self.confirm_bulk = false;
    }

    /// Ctrl/Cmd+click toggles, Shift+click selects a range from the last ticked key.
    fn click_select(&mut self, key: Option<&str>, folder: &str, shift: bool) {
        self.confirm_bulk = false;
        match (key, shift) {
            (Some(k), true) => {
                let anchor = self.sel_anchor.clone().unwrap_or_else(|| k.to_string());
                let range = key_tree::range_between(&self.visible_keys(), &anchor, k);
                self.sel.extend(range);
            }
            (Some(k), false) => {
                if !self.sel.remove(k) {
                    self.sel.insert(k.to_string());
                }
                self.sel_anchor = Some(k.to_string());
            }
            (None, _) => {
                let keys = key_tree::folder_keys(&self.keys, folder, &self.settings.delimiter);
                self.toggle_all(keys);
            }
        }
    }

    fn delete_selected(&mut self) {
        let keys: Vec<String> = self.sel.iter().cloned().collect();
        let Some(c) = self.con.as_mut() else { return };
        match redis_client::unlink_many(c, &keys) {
            Ok(n) => {
                for k in &keys {
                    self.close_tab(k);
                    self.details.remove(k);
                }
                self.clear_selection();
                self.reload_keys();
                self.status = format!("deleted {n} of {} keys · {}", keys.len(), self.status);
            }
            Err(e) => self.status = format!("bulk delete failed: {e}"),
        }
    }

    fn select_db(&mut self, n: u32) {
        let out = self.run(&["SELECT".into(), n.to_string()]);
        if out != "OK" {
            self.status = format!("SELECT {n}: {out}");
            return;
        }
        self.db = n;
        self.clear_selection();
        self.open.clear();
        self.active = None;
        self.details.clear();
        self.prompt = None;
        self.newkey = None;
        self.confirm_delete = false;
        self.reload_keys();
    }

    fn load_details(&mut self, key: &str) {
        let Some(c) = self.con.as_mut() else { return };
        match redis_client::key_info(c, key) {
            Ok(i) => {
                self.details.insert(key.to_string(), i);
            }
            Err(e) => self.status = format!("{key}: {e}"),
        }
    }

    /// Fills the inline editors (TTL, value) from the details of the open key.
    fn sync_editors(&mut self) {
        let Some(d) = self.active.as_ref().and_then(|k| self.details.get(k)) else {
            self.ttl_edit.clear();
            self.value_edit.clear();
            return;
        };
        self.hex = false;
        self.anchor = None;
        self.ttl_edit = d.ttl.map(|t| t.to_string()).unwrap_or_default();
        self.value_edit = match (d.kind.as_str(), d.rows.first()) {
            ("string", Some((_, v))) if d.total as usize <= redis_client::MAX_BYTES && !v.contains('\u{FFFD}') => v.clone(),
            ("json", Some((_, v))) if serde_json::from_str::<serde_json::Value>(v).is_ok() => v.clone(),
            _ => String::new(),
        };
    }

    /// True when the open key has a whole-value editor (a string up to 64 KB without binary data, or JSON).
    fn has_editor(&self) -> bool {
        self.active.as_ref().and_then(|k| self.details.get(k)).is_some_and(|d| {
            match (d.kind.as_str(), d.rows.first()) {
                ("string", Some((_, v))) => d.total as usize <= redis_client::MAX_BYTES && !v.contains('\u{FFFD}'),
                ("json", Some((_, v))) => serde_json::from_str::<serde_json::Value>(v).is_ok(),
                _ => false,
            }
        })
    }

    fn apply_ttl(&mut self) {
        let Some(key) = self.active.clone() else { return };
        let args = match commands::parse_ttl(&self.ttl_edit) {
            Err(e) => {
                self.status = e;
                return;
            }
            Ok(None) => vec!["PERSIST".to_string(), key.clone()],
            Ok(Some(n)) => vec!["EXPIRE".to_string(), key.clone(), n.to_string()],
        };
        let out = self.run(&args);
        self.load_details(&key);
        self.sync_editors();
        self.reload_keys();
        self.status = format!("{}: {out}", args[0]);
    }

    fn save_value(&mut self) {
        let Some(key) = self.active.clone() else { return };
        if self.hex {
            self.status = "the hex view is read-only: switch back to Text to edit and save".into();
            return;
        }
        let kind = self.details.get(&key).map(|d| d.kind.clone()).unwrap_or_default();
        let args = match kind.as_str() {
            "string" => vec!["SET".to_string(), key.clone(), self.value_edit.clone(), "KEEPTTL".to_string()],
            "json" => match commands::compact_json(&self.value_edit) {
                Ok(j) => vec!["JSON.SET".to_string(), key.clone(), "$".to_string(), j],
                Err(e) => {
                    self.status = e;
                    return;
                }
            },
            _ => return,
        };
        let out = self.run(&args);
        self.load_details(&key);
        self.sync_editors();
        self.status = format!("saved {key}: {out}");
    }

    fn select(&mut self, key: &str) {
        self.load_details(key);
        if !self.open.iter().any(|k| k == key) {
            self.open.push(key.to_string());
        }
        self.active = Some(key.to_string());
        self.confirm_delete = false;
        self.prompt = None;
        self.sync_editors();
    }

    fn close_tab(&mut self, key: &str) {
        self.open.retain(|k| k != key);
        if self.active.as_deref() == Some(key) {
            self.active = self.open.last().cloned();
        }
    }

    fn run(&mut self, args: &[String]) -> String {
        let out = match self.con.as_mut() {
            Some(c) => commands::exec(c, args),
            None => "(not connected)".into(),
        };
        if !commands::is_read(&args[0]) {
            self.record_op(args.join(" "), out.lines().next().unwrap_or_default().to_string());
        }
        out
    }

    fn record_op(&mut self, command: String, result: String) {
        // the password of a connection URL never reaches the history: only Redis commands are recorded here
        self.ops.push((hhmmss(now_secs()), command, result));
        if self.ops.len() > 500 {
            self.ops.remove(0);
        }
    }

    fn open_page(&mut self, p: Page) {
        if p != Page::Info && !self.extra.contains(&p) {
            self.extra.push(p);
        }
        self.page = p;
        self.active = None;
        self.confirm_delete = false;
        match p {
            Page::Slow => self.load_slow(),
            Page::Memory => self.run_memory(),
            Page::Settings => {
                self.set_delim = self.settings.delimiter.clone();
                self.set_max = self.settings.max_keys.to_string();
            }
            _ => {}
        }
    }

    fn close_page(&mut self, p: Page) {
        self.extra.retain(|x| *x != p);
        if self.page == p {
            self.page = Page::Info;
        }
    }

    fn load_slow(&mut self) {
        let Some(c) = self.con.as_mut() else { return };
        match redis_client::slowlog(c, 128) {
            Ok(v) => {
                self.status = format!("{} slow commands", v.len());
                self.slow = v;
            }
            Err(e) => self.status = format!("SLOWLOG: {e}"),
        }
    }

    fn run_memory(&mut self) {
        let Some(c) = self.con.as_mut() else { return };
        match memory::read_usage(c, &self.keys, &self.kinds) {
            Ok(items) => {
                self.status = format!("memory analysis of {} keys", items.len());
                self.mem = Some(memory::analyze(&items, &self.settings.delimiter, 50));
            }
            Err(e) => self.status = format!("memory analysis failed: {e}"),
        }
    }

    fn save_settings(&mut self) {
        match settings::validate(&self.set_delim, &self.set_max) {
            Err(e) => self.status = e,
            Ok(s) => {
                self.settings = s;
                self.status = match settings::save(&self.settings) {
                    Ok(()) => "settings saved".into(),
                    Err(e) => format!("applied, but not saved: {e}"),
                };
                self.reload_keys();
            }
        }
    }

    /// Writes the selected keys (or all listed keys) to a JSON file in Downloads; big keys are skipped.
    fn export_keys(&mut self) {
        let keys: Vec<String> = if self.sel.is_empty() { self.keys.iter().take(1000).cloned().collect() } else { self.sel.iter().cloned().collect() };
        let Some(c) = self.con.as_mut() else { return };
        let (mut items, mut skipped) = (Vec::new(), 0);
        for k in &keys {
            let Ok(i) = redis_client::key_info(c, k) else {
                skipped += 1;
                continue;
            };
            let complete = match i.kind.as_str() {
                "string" => i.total as usize <= redis_client::MAX_BYTES,
                "json" => i.rows.first().is_some_and(|r| !r.1.starts_with("(too large")),
                "stream" | "none" => false,
                _ => i.total as usize <= i.rows.len(),
            };
            if !complete {
                skipped += 1;
                continue;
            }
            let rows = if i.kind == "json" { i.rows.iter().map(|(a, v)| (a.clone(), commands::compact_json(v).unwrap_or_else(|_| v.clone()))).collect() } else { i.rows.clone() };
            items.push(transfer::Item { key: k.clone(), kind: i.kind.clone(), ttl: i.ttl, rows });
        }
        let dir = std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Downloads")).filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir);
        let file = dir.join(format!("redis-export-db{}-{}.json", self.db, now_secs()));
        self.status = match std::fs::write(&file, transfer::export_json(&items)) {
            Ok(()) => format!("exported {} keys to {}{}", items.len(), file.display(), if skipped > 0 { format!(" ({skipped} skipped: too big, stream or unreadable)") } else { String::new() }),
            Err(e) => format!("export failed: {e}"),
        };
    }

    fn import_keys(&mut self, path: &str) {
        let items = match std::fs::read_to_string(expand_home(path)).map_err(|e| e.to_string()).and_then(|t| transfer::parse_import(&t)) {
            Ok(i) => i,
            Err(e) => {
                self.status = format!("import: {e}");
                return;
            }
        };
        let (mut created, mut existing, mut failed, mut first_err) = (0, 0, 0, String::new());
        for it in &items {
            if self.run(&["EXISTS".into(), it.key.clone()]) != "(integer) 0" {
                existing += 1;
                continue;
            }
            match transfer::restore_commands(it) {
                Err(e) => {
                    failed += 1;
                    first_err = if first_err.is_empty() { e } else { first_err };
                }
                Ok(cmds) => {
                    let bad = cmds.iter().map(|c| self.run(c)).find(|o| o.starts_with("(error)"));
                    match bad {
                        Some(e) => {
                            failed += 1;
                            first_err = if first_err.is_empty() { format!("{}: {e}", it.key) } else { first_err };
                        }
                        None => created += 1,
                    }
                }
            }
        }
        self.reload_keys();
        self.status = format!("imported {created} keys, {existing} already existed, {failed} failed{} · {}", if first_err.is_empty() { String::new() } else { format!(" ({first_err})") }, self.status);
    }

    fn import_cmds(&mut self, path: &str) {
        let text = match std::fs::read_to_string(expand_home(path)) {
            Ok(t) => t,
            Err(e) => {
                self.status = format!("import: {e}");
                return;
            }
        };
        let (mut ok, mut failed, mut first_err) = (0, 0, String::new());
        for line in transfer::command_lines(&text).into_iter().take(10_000) {
            let out = match commands::tokenize(line) {
                Ok(a) if !a.is_empty() => self.run(&a),
                Ok(_) => continue,
                Err(e) => format!("(error) {e}"),
            };
            if out.starts_with("(error)") || out.starts_with("(blocked)") || out.starts_with("(refused)") {
                failed += 1;
                if first_err.is_empty() {
                    first_err = format!("{line} → {out}");
                }
            } else {
                ok += 1;
            }
        }
        self.reload_keys();
        self.status = format!("ran {ok} commands, {failed} failed{} · {}", if first_err.is_empty() { String::new() } else { format!(" (first: {first_err})") }, self.status);
    }

    fn delete_active(&mut self) {
        let Some(key) = self.active.clone() else { return };
        let out = self.run(&["UNLINK".into(), key.clone()]);
        self.confirm_delete = false;
        if out.starts_with("(error)") {
            self.status = format!("UNLINK {key}: {out}");
            return;
        }
        self.close_tab(&key);
        self.details.remove(&key);
        self.reload_keys();
        self.status = format!("deleted {key} · {}", self.status);
    }

    fn open_prompt(&mut self, action: Action, prefill: String) {
        self.prompt = Some((PromptKind::Act(action), prefill));
        self.set_focus(Focus::Prompt);
    }

    fn submit_prompt(&mut self) {
        let Some((kind, text)) = self.prompt.clone() else { return };
        match kind {
            PromptKind::NewConnection => {
                let text = text.trim().to_string();
                if !(text.starts_with("redis://") || text.starts_with("rediss://")) {
                    self.status = "URL must start with redis:// or rediss://".into();
                    return;
                }
                let same = connections::split_password(&text).0;
                if self.urls.iter().any(|u| connections::split_password(u).0 == same) {
                    self.status = "that connection already exists (same server and user)".into();
                    return;
                }
                if let Err(e) = redis_client::connect(&text) {
                    self.status = format!("cannot connect, not saved: {e}");
                    return;
                }
                self.urls.push(text);
                self.meta.push(connections::Meta::default());
                let saved = connections::save(&self.urls, &self.meta);
                self.connect(self.urls.len() - 1);
                self.status = match saved {
                    Ok(()) => format!("connection saved · {}", self.status),
                    Err(e) => format!("connected, but not saved: {e}"),
                };
            }
            PromptKind::ImportKeys => {
                self.prompt = None;
                self.set_focus(Focus::None);
                self.import_keys(text.trim());
                return;
            }
            PromptKind::ImportCmds => {
                self.prompt = None;
                self.set_focus(Focus::None);
                self.import_cmds(text.trim());
                return;
            }
            PromptKind::NameConnection(i) => {
                self.meta[i].name = text.trim().to_string();
                self.status = match connections::save(&self.urls, &self.meta) {
                    Ok(()) => "connection renamed".into(),
                    Err(e) => format!("renamed, but not saved: {e}"),
                };
            }
            PromptKind::EditConnection(i) => {
                let text = text.trim().to_string();
                if !(text.starts_with("redis://") || text.starts_with("rediss://")) {
                    self.status = "URL must start with redis:// or rediss://".into();
                    return;
                }
                let same = connections::split_password(&text).0;
                if self.urls.iter().enumerate().any(|(j, u)| j != i && connections::split_password(u).0 == same) {
                    self.status = "another connection already has that server and user".into();
                    return;
                }
                if let Err(e) = redis_client::connect(&text) {
                    self.status = format!("cannot connect, not changed: {e}");
                    return;
                }
                let old = std::mem::replace(&mut self.urls[i], text);
                if connections::split_password(&old).0 != same {
                    connections::forget(&old); // the keychain entry is keyed by the stripped URL
                }
                let saved = connections::save(&self.urls, &self.meta);
                self.connect(i);
                self.status = match saved {
                    Ok(()) => format!("connection updated · {}", self.status),
                    Err(e) => format!("connected, but not saved: {e}"),
                };
            }
            PromptKind::Act(action) => {
                let Some(key) = self.active.clone() else { return };
                let ktype = self.details.get(&key).map(|d| d.kind.clone()).unwrap_or_default();
                match commands::action_args(action, &ktype, &key, &text) {
                    Err(e) => {
                        self.status = e;
                        return;
                    }
                    Ok(args) => {
                        let out = self.run(&args);
                        let mut msg = format!("{}: {out}", args[0]);
                        if action == Action::Rename && out != "(integer) 1" {
                            if out == "(integer) 0" {
                                msg = "RENAMENX: target key already exists, nothing changed".into();
                            }
                        } else if action == Action::Rename {
                            self.close_tab(&key);
                            self.details.remove(&key);
                            self.reload_keys();
                            self.select(&text.trim().to_string());
                        } else {
                            self.load_details(&key);
                            self.reload_keys();
                        }
                        self.status = msg; // after the reloads, which would overwrite it
                    }
                }
            }
        }
        self.prompt = None;
        self.set_focus(Focus::None);
    }

    fn submit_newkey(&mut self) {
        let Some(f) = self.newkey.as_ref() else { return };
        let kind = commands::KEY_TYPES[f.kind];
        let key = f.name.trim().to_string();
        let args = match commands::new_key_command(kind, &key, &f.a, &f.b) {
            Ok(a) => a,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let ttl = match commands::parse_ttl(&f.ttl) {
            Ok(t) => t,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        if self.run(&["EXISTS".into(), key.clone()]) != "(integer) 0" {
            self.status = format!("{key} already exists (or cannot be checked); not created");
            return;
        }
        let out = self.run(&args);
        if out.starts_with("(error)") {
            self.status = format!("{}: {out}", args[0]);
            return;
        }
        let mut note = String::new();
        if let Some(t) = ttl {
            let r = self.run(&["EXPIRE".into(), key.clone(), t.to_string()]);
            if r != "(integer) 1" {
                note = format!(" (TTL not set: {r})");
            }
        }
        self.newkey = None;
        self.set_focus(Focus::None);
        self.reload_keys();
        self.select(&key);
        self.status = format!("created {key}{note} · {}", self.status);
    }

    fn newkey_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.newkey.as_ref()?;
        let kind = commands::KEY_TYPES[f.kind];
        let (la, lb) = commands::key_form_labels(kind);
        let chips = commands::KEY_TYPES.iter().enumerate().map(|(i, t)| {
            let on = i == f.kind;
            let c = kind_color(t);
            div()
                .id(SharedString::from(format!("nk-type-{t}")))
                .cursor_pointer()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(if on { c } else { BORDER }))
                .text_color(rgb(if on { c } else { FG_MUTED }))
                .text_size(px(12.))
                .when(on, |d| d.bg(rgb(MUTED)))
                .hover(|d| d.bg(rgb(MUTED)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.newkey.as_mut() {
                        f.kind = i;
                        f.b.clear();
                    }
                    cx.notify();
                }))
                .child(t.to_string())
        }).collect::<Vec<_>>();
        let input = |id: &'static str, label: &str, text: &str, focus: Focus, tall: bool, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(label.to_string()))
                .child(
                    div()
                        .id(id)
                        .cursor_text()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.click_focus(focus);
                            cx.notify();
                        }))
                        .child(self.ifield(focus, text, "", cx).when(tall, |d| d.min_h(px(140.)).items_start())),
                )
        };
        // value-like inputs are big: a string, a list item, a hash or stream value
        let name_in = input("nk-name", "Key name", &f.name, Focus::NewKeyName, false, cx);
        let a_in = input("nk-a", la, &f.a, Focus::NewKeyA, matches!(kind, "string" | "list"), cx);
        let ttl_in = input("nk-ttl", "TTL in seconds (empty or -1 = no expiry)", &f.ttl, Focus::NewKeyTtl, false, cx);
        let b_in = lb.map(|l| input("nk-b", l, &f.b, Focus::NewKeyB, matches!(kind, "hash" | "stream"), cx));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(0x00000066))
                .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(
                    div()
                        .w(px(640.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_4()
                        .rounded_lg()
                        .bg(rgb(CARD))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .occlude()
                        .child(div().text_size(px(15.)).child("New key"))
                        .child(div().flex().flex_col().gap_1().child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Data type")).child(div().flex().flex_wrap().gap_2().children(chips)))
                        .child(name_in)
                        .child(a_in)
                        .children(b_in)
                        .child(ttl_in)
                        .children(commands::parse_ttl(&f.ttl).err().map(|e| div().text_size(px(11.)).text_color(rgb(DANGER)).child(e)))
                        .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Tab = next field · Enter = Create · Shift+Enter = new line · Esc = cancel"))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(btn("nk-cancel", "Cancel", FG).on_click(cx.listener(|this, _, _, cx| {
                                    this.newkey = None;
                                    this.set_focus(Focus::None);
                                    cx.notify();
                                })))
                                .child(btn("nk-create", "Create", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_newkey();
                                    cx.notify();
                                }))),
                        ),
                )
                .into_any_element(),
        )
    }

    fn submit_console(&mut self) {
        let line = std::mem::take(&mut self.console_in);
        self.caret = None;
        self.hist_pos = None;
        if line.trim().is_empty() {
            return;
        }
        if self.history.last() != Some(&line) {
            self.history.push(line.clone());
            if self.history.len() > MAX_HISTORY {
                self.history.remove(0);
            }
        }
        self.console_out.push(ConsoleLine::Cmd(line.clone()));
        match commands::tokenize(&line) {
            Err(e) => self.console_out.push(ConsoleLine::Err(format!("(error) {e}"))),
            Ok(args) => {
                let out = self.run(&args);
                let total = out.lines().count();
                for l in out.lines().take(MAX_CONSOLE_LINES) {
                    let bad = l.starts_with("(error)") || l.starts_with("(blocked)") || l.starts_with("(refused)");
                    self.console_out.push(if bad { ConsoleLine::Err(l.to_string()) } else { ConsoleLine::Out(l.to_string()) });
                }
                if total > MAX_CONSOLE_LINES {
                    self.console_out.push(ConsoleLine::Out(format!("… {} more lines hidden", total - MAX_CONSOLE_LINES)));
                }
                if !commands::is_read(&args[0]) {
                    if let Some(k) = self.active.clone() {
                        self.load_details(&k);
                    }
                    self.reload_keys();
                }
            }
        }
        let n = self.console_out.len();
        if n > MAX_CONSOLE_LINES {
            self.console_out.drain(..n - MAX_CONSOLE_LINES);
        }
        self.console_scroll.scroll_to_item(self.console_out.len().saturating_sub(1));
    }

    /// ↑ (`back`) / ↓ through the typed commands, like a shell.
    fn history_nav(&mut self, back: bool) {
        if self.history.is_empty() {
            return;
        }
        let last = self.history.len() - 1;
        self.hist_pos = match (self.hist_pos, back) {
            (None, true) => Some(last),
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) if p < last => Some(p + 1),
            _ => None,
        };
        self.console_in = self.hist_pos.map(|p| self.history[p].clone()).unwrap_or_default();
        self.caret = None;
        self.anchor = None;
    }

    fn clear_console(&mut self) {
        self.console_out.clear();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        self.extend = m.shift;
        match k.key.as_str() {
            "enter" if m.shift && matches!(self.focus, Focus::NewKeyA | Focus::NewKeyB) => self.edit_focused(Edit::Insert("\n")),
            "enter" => match self.focus {
                Focus::Search => self.reload_keys(),
                Focus::Console => self.submit_console(),
                Focus::Prompt => self.submit_prompt(),
                Focus::NewKeyName | Focus::NewKeyA | Focus::NewKeyB | Focus::NewKeyTtl => self.submit_newkey(),
                Focus::Confirm => self.run_confirm(),
                Focus::KeyTtl => self.apply_ttl(),
                Focus::SetDelim | Focus::SetMax => self.save_settings(),
                Focus::KeyValue => self.edit_focused(Edit::Insert("\n")),
                Focus::None => {}
            },
            "tab" if self.newkey.is_some() => {
                let two = self.newkey.as_ref().is_some_and(|f| commands::key_form_labels(commands::KEY_TYPES[f.kind]).1.is_some());
                self.focus = match self.focus {
                    Focus::NewKeyName => Focus::NewKeyA,
                    Focus::NewKeyA if two => Focus::NewKeyB,
                    Focus::NewKeyA | Focus::NewKeyB => Focus::NewKeyTtl,
                    _ => Focus::NewKeyName,
                };
                self.caret = None;
            }
            "up" if self.focus == Focus::Console && !self.console_in.contains('\n') => self.history_nav(true),
            "down" if self.focus == Focus::Console && !self.console_in.contains('\n') => self.history_nav(false),
            "j" if m.platform || m.control => self.console = !self.console,
            "r" if m.platform || m.control => self.reload_current_db(),
            "l" if m.control => self.clear_console(),
            "k" if m.platform => self.clear_console(),
            "a" if (m.platform || m.control) && self.focus != Focus::None => self.select_all(),
            "c" if (m.platform || m.control) && self.focus != Focus::None => {
                if let Some(t) = self.selected_text() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                }
            }
            "x" if (m.platform || m.control) && self.focus != Focus::None => {
                if let Some(t) = self.selected_text() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                    self.edit_focused(Edit::Backspace);
                }
            }
            "a" if (m.platform || m.control) && self.focus == Focus::None && !self.keys.is_empty() => {
                self.sel = self.keys.iter().cloned().collect();
                self.confirm_bulk = false;
                self.status = format!("{} keys selected", self.sel.len());
            }
            "s" if (m.platform || m.control) && self.focus == Focus::KeyValue => self.save_value(),
            "escape" => {
                self.confirm = None;
                self.clear_selection();
                self.newkey = None;
                self.menu = None;
                self.prompt = None;
                self.confirm_delete = false;
                self.set_focus(Focus::None);
            }
            key => {
                let jump = m.platform || m.control;
                let edit_text; // owned text for Insert
                let e = match key {
                    "backspace" => Edit::Backspace,
                    "delete" => Edit::Delete,
                    "left" if jump => Edit::Home,
                    "right" if jump => Edit::End,
                    "left" => Edit::Left,
                    "right" => Edit::Right,
                    "home" => Edit::Home,
                    "end" => Edit::End,
                    "up" => Edit::Up,
                    "down" => Edit::Down,
                    "v" if jump => {
                        edit_text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                        // single-line fields get one line; the multi-line value inputs keep newlines
                        let multi = matches!(self.focus, Focus::NewKeyA | Focus::NewKeyB);
                        let t = if multi { edit_text } else { edit_text.replace('\n', " ") };
                        self.edit_focused(Edit::Insert(&t));
                        cx.notify();
                        return;
                    }
                    _ if jump => return,
                    _ => match k.key_char.as_deref() {
                        Some(t) => {
                            edit_text = t.to_string();
                            Edit::Insert(&edit_text)
                        }
                        None => return,
                    },
                };
                self.edit_focused(e);
            }
        }
        cx.notify();
    }

    /// Applies an edit at the caret of the focused field.
    fn edit_focused(&mut self, e: Edit) {
        let numeric = self.focus == Focus::SetMax || self.focus == Focus::NewKeyTtl || self.focus == Focus::KeyTtl || (self.focus == Focus::Prompt && matches!(self.prompt, Some((PromptKind::Act(Action::Ttl), _))));
        let buf = match self.focus {
            Focus::Search => &mut self.search,
            Focus::Console => &mut self.console_in,
            Focus::NewKeyName | Focus::NewKeyA | Focus::NewKeyB | Focus::NewKeyTtl => match (self.newkey.as_mut(), self.focus) {
                (Some(f), Focus::NewKeyName) => &mut f.name,
                (Some(f), Focus::NewKeyA) => &mut f.a,
                (Some(f), Focus::NewKeyB) => &mut f.b,
                (Some(f), _) => &mut f.ttl,
                (None, _) => return,
            },
            Focus::Prompt => match self.prompt.as_mut() {
                Some((_, b)) => b,
                None => return,
            },
            Focus::Confirm => match self.confirm.as_mut() {
                Some(c) => &mut c.typed,
                None => return,
            },
            Focus::SetDelim => &mut self.set_delim,
            Focus::SetMax => &mut self.set_max,
            Focus::KeyTtl => &mut self.ttl_edit,
            Focus::KeyValue => &mut self.value_edit,
            Focus::None => return,
        };
        let len = buf.chars().count();
        let at = self.caret.unwrap_or(len).min(len);
        let sel = self.anchor.map(|a| a.min(len)).filter(|a| *a != at).map(|a| (a.min(at), a.max(at)));
        // TTL inputs drop every character except digits and `-`, typed or pasted
        let cleaned;
        let e = match e {
            Edit::Insert(t) if numeric => {
                cleaned = if self.focus == Focus::SetMax { commands::digits_only(t) } else { commands::ttl_chars(t) };
                if cleaned.is_empty() {
                    return;
                }
                Edit::Insert(&cleaned)
            }
            other => other,
        };
        let moving = matches!(e, Edit::Left | Edit::Right | Edit::Home | Edit::End | Edit::Up | Edit::Down);
        if moving {
            if self.extend {
                self.anchor.get_or_insert(at);
            } else if let Some((s, en)) = sel {
                // no Shift: the arrows collapse the selection to its start or end
                self.caret = Some(if matches!(e, Edit::Left | Edit::Up | Edit::Home) { s } else { en });
                self.anchor = None;
                return;
            } else {
                self.anchor = None;
            }
            self.caret = Some(text_edit::apply(buf, at, e));
            return;
        }
        // typing, pasting or deleting replaces the selection
        let mut at = at;
        if let Some((s, en)) = sel {
            at = text_edit::delete_range(buf, s, en);
            self.anchor = None;
            if matches!(e, Edit::Backspace | Edit::Delete) {
                self.caret = Some(at);
                return;
            }
        }
        self.anchor = None;
        self.caret = Some(text_edit::apply(buf, at, e));
    }

    /// Focuses a field by a click without moving the caret the mouse down already placed.
    fn click_focus(&mut self, f: Focus) {
        if self.focus != f {
            self.set_focus(f);
        }
    }

    /// A text field that reports where it is painted and reacts to the mouse (click, drag, double click).
    fn ifield(&self, f: Focus, text: &str, placeholder: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let store = self.field_bounds.clone();
        field(text, placeholder, self.focus == f, self.cursor())
            .relative()
            .id(SharedString::from(format!("field-{f:?}")))
            .child(
                gpui::canvas(
                    move |b, _, _| {
                        store.borrow_mut().insert(f, b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                this.field_mouse_down(f, ev, window);
                cx.notify();
            }))
    }

    /// Char index of the text of field `f` under a window position.
    fn index_under(&self, f: Focus, pos: Point<Pixels>, window: &Window) -> Option<usize> {
        let text = self.focused_text()?;
        let b = *self.field_bounds.borrow().get(&f)?;
        let ts = window.text_system();
        let font = gpui::Font {
            family: MONO.into(),
            features: gpui::FontFeatures::default(),
            fallbacks: None,
            weight: gpui::FontWeight::NORMAL,
            style: gpui::FontStyle::Normal,
        };
        let char_w = ts.advance(ts.resolve_font(&font), px(12.), 'm').map_or(7.2, |s| f32::from(s.width));
        // the text starts after the 1 px border, the 8 px side padding and the 4 px top padding
        let dx = f32::from(pos.x) - (f32::from(b.origin.x) + 9.0);
        let dy = f32::from(pos.y) - (f32::from(b.origin.y) + 5.0);
        Some(text_edit::index_at(text, dx, dy, char_w, LINE_H))
    }

    fn field_mouse_down(&mut self, f: Focus, ev: &MouseDownEvent, window: &Window) {
        self.click_focus(f);
        let Some(idx) = self.index_under(f, ev.position, window) else { return };
        let Some(text) = self.focused_text().cloned() else { return };
        match ev.click_count {
            2 => {
                let (a, e) = text_edit::word_at(&text, idx);
                self.anchor = Some(a);
                self.caret = Some(e);
            }
            n if n >= 3 => {
                self.anchor = Some(0);
                self.caret = Some(text.chars().count());
            }
            _ => {
                if ev.modifiers.shift {
                    let cur = self.caret.unwrap_or(text.chars().count());
                    self.anchor.get_or_insert(cur);
                } else {
                    self.anchor = Some(idx);
                }
                self.caret = Some(idx);
                self.drag_sel = Some(f);
            }
        }
    }

    fn cursor(&self) -> Cursor {
        Cursor { caret: self.caret, anchor: self.anchor }
    }

    /// The text of the focused field, to read the selection from.
    fn focused_text(&self) -> Option<&String> {
        match self.focus {
            Focus::Search => Some(&self.search),
            Focus::Console => Some(&self.console_in),
            Focus::NewKeyName | Focus::NewKeyA | Focus::NewKeyB | Focus::NewKeyTtl => self.newkey.as_ref().map(|f| match self.focus {
                Focus::NewKeyName => &f.name,
                Focus::NewKeyA => &f.a,
                Focus::NewKeyB => &f.b,
                _ => &f.ttl,
            }),
            Focus::Prompt => self.prompt.as_ref().map(|p| &p.1),
            Focus::Confirm => self.confirm.as_ref().map(|c| &c.typed),
            Focus::SetDelim => Some(&self.set_delim),
            Focus::SetMax => Some(&self.set_max),
            Focus::KeyTtl => Some(&self.ttl_edit),
            Focus::KeyValue => Some(&self.value_edit),
            Focus::None => None,
        }
    }

    fn select_all(&mut self) {
        if let Some(len) = self.focused_text().map(|t| t.chars().count()) {
            self.anchor = Some(0);
            self.caret = Some(len);
        }
    }

    /// The selected text of the focused field, if anything is selected.
    fn selected_text(&self) -> Option<String> {
        let t = self.focused_text()?;
        let len = t.chars().count();
        let at = self.caret.unwrap_or(len).min(len);
        let a = self.anchor?.min(len);
        (a != at).then(|| text_edit::slice(t, a, at))
    }

    fn set_focus(&mut self, f: Focus) {
        self.focus = f;
        self.caret = None;
        self.anchor = None;
    }

    /// Disconnects without removing the entry; clicking it connects again.
    fn close_connection(&mut self, i: usize) {
        if i != self.cur {
            return;
        }
        self.con = None;
        self.keys.clear();
        self.kinds.clear();
        self.tree = key_tree::Node::default();
        self.dbs.clear();
        self.open.clear();
        self.active = None;
        self.details.clear();
        self.clear_selection();
        self.status = "connection closed".into();
    }

    fn run_confirm(&mut self) {
        let Some(c) = self.confirm.as_ref() else { return };
        if c.typed != c.word {
            self.status = format!("type {} to confirm", c.word);
            return;
        }
        let action = c.action;
        self.confirm = None;
        self.set_focus(Focus::None);
        match action {
            ConfirmAction::FlushDb(n) => self.flush_db(n),
        }
    }

    fn confirm_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let ready = c.typed == c.word;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(0x00000066))
                .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(
                    div()
                        .w(px(460.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_4()
                        .rounded_lg()
                        .bg(rgb(BG))
                        .border_1()
                        .border_color(rgb(DANGER_BORDER))
                        .occlude()
                        .child(div().text_size(px(15.)).text_color(rgb(DANGER)).child(c.title.clone()))
                        .child(div().text_color(rgb(FG)).child(c.body.clone()))
                        .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(format!("Type {} to confirm", c.word)))
                        .child(
                            div()
                                .id("confirm-input")
                                .cursor_text()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.click_focus(Focus::Confirm);
                                    cx.notify();
                                }))
                                .child(self.ifield(Focus::Confirm, &c.typed, "", cx)),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(btn("confirm-cancel", "Cancel", FG).on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm = None;
                                    this.set_focus(Focus::None);
                                    cx.notify();
                                })))
                                .child(
                                    btn("confirm-ok", "Flush", DANGER)
                                        .when(ready, |d| d.bg(rgb(DANGER)).text_color(rgb(0xFFFFFF)))
                                        .when(!ready, |d| d.opacity(0.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run_confirm();
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn duplicate_connection(&mut self, i: usize) {
        let url = self.urls[i].clone();
        let name = format!("{} copy", connections::display_name(&url, &self.meta[i]));
        self.urls.insert(i + 1, url);
        self.meta.insert(i + 1, connections::Meta { name, color: self.meta[i].color });
        if self.cur > i {
            self.cur += 1;
        }
        self.status = match connections::save(&self.urls, &self.meta) {
            Ok(()) => "connection duplicated".into(),
            Err(e) => format!("duplicated, but not saved: {e}"),
        };
    }

    fn set_color(&mut self, i: usize, color: Option<u32>) {
        self.meta[i].color = color;
        if let Err(e) = connections::save(&self.urls, &self.meta) {
            self.status = format!("color changed, but not saved: {e}");
        }
    }

    /// FLUSHDB on database `n` after the typed confirmation (the console refuses it).
    fn flush_db(&mut self, n: u32) {
        if self.db != n {
            self.select_db(n);
        }
        let out = match self.con.as_mut() {
            Some(c) => match redis::cmd("FLUSHDB").query::<String>(c) {
                Ok(s) => s,
                Err(e) => format!("(error) {e}"),
            },
            None => "(not connected)".into(),
        };
        self.clear_selection();
        self.open.clear();
        self.active = None;
        self.details.clear();
        self.reload_keys();
        self.status = format!("FLUSHDB db{n}: {out} · {}", self.status);
    }

    fn remove_connection(&mut self, i: usize) {
        if self.urls.len() < 2 {
            self.status = "cannot remove the only connection".into();
            return;
        }
        let gone = self.urls.remove(i);
        self.meta.remove(i);
        // a duplicated connection shares the keychain entry, so keep it while another one uses it
        let still_used = self.urls.iter().any(|u| connections::split_password(u).0 == connections::split_password(&gone).0);
        if !still_used {
            connections::forget(&gone);
        }
        let saved = connections::save(&self.urls, &self.meta);
        if i < self.cur {
            self.cur -= 1;
        } else if i == self.cur {
            self.connect(self.cur.min(self.urls.len() - 1));
        }
        if let Err(e) = saved {
            self.status = format!("connection removed, but not saved: {e}");
        }
    }

    /// Current value of a string key when it can be edited without loss, else empty.
    fn edit_prefill(&self, key: &str) -> String {
        match self.details.get(key) {
            Some(d) if d.kind == "string" && (d.total as usize) <= redis_client::MAX_BYTES => {
                d.rows.first().map(|r| r.1.clone()).filter(|v| !v.contains('\u{FFFD}')).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    fn menu_item(&self, id: &str, label: &str, color: u32, cx: &mut Context<Self>, act: impl Fn(&mut Self) + 'static) -> AnyElement {
        div()
            .id(SharedString::from(format!("menu-{id}")))
            .cursor_pointer()
            .px_3()
            .py(px(5.))
            .text_size(px(12.))
            .text_color(rgb(color))
            .hover(|d| d.bg(rgb(MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.menu = None;
                act(this);
                cx.notify();
            }))
            .child(label.to_string())
            .into_any_element()
    }

    fn menu_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (pos, target) = self.menu.clone()?;
        let items: Vec<AnyElement> = match target {
            MenuTarget::Conn(i) => vec![
                self.menu_item("conn-reload", "Reload (reconnect)", FG, cx, move |t| t.connect(i)),
                self.menu_item("conn-slow", "Slow Query", FG, cx, move |t| {
                    if t.cur != i || t.con.is_none() {
                        t.connect(i);
                    }
                    t.open_page(Page::Slow);
                }),
                self.menu_item("conn-mem", "Memory Analysis", FG, cx, move |t| {
                    if t.cur != i || t.con.is_none() {
                        t.connect(i);
                    }
                    t.open_page(Page::Memory);
                }),
                self.menu_item("conn-close", "Close connection", FG, cx, move |t| t.close_connection(i)),
                self.menu_item("conn-rename", "Rename", FG, cx, move |t| {
                    t.prompt = Some((PromptKind::NameConnection(i), t.meta[i].name.clone()));
                    t.set_focus(Focus::Prompt);
                }),
                self.menu_item("conn-dup", "Duplicate connection", FG, cx, move |t| t.duplicate_connection(i)),
                self.menu_item("conn-color", "Mark color…", FG, cx, move |t| {
                    t.menu = Some((pos, MenuTarget::ConnColor(i))); // reopen at the same place, listing the colors
                }),
                self.menu_item("conn-edit", "Edit connection", FG, cx, move |t| {
                    t.prompt = Some((PromptKind::EditConnection(i), t.urls[i].clone()));
                    t.set_focus(Focus::Prompt);
                }),
                self.menu_item("conn-remove", "Remove connection", DANGER, cx, move |t| t.remove_connection(i)),
            ],
            MenuTarget::ConnColor(i) => {
                let mut v: Vec<AnyElement> = connections::COLORS
                    .iter()
                    .map(|&(name, c)| {
                        let label = format!("{} {name}", if self.meta[i].color == Some(c) { "●" } else { "○" });
                        self.menu_item(&format!("color-{name}"), &label, c, cx, move |t| t.set_color(i, Some(c)))
                    })
                    .collect();
                v.push(self.menu_item("color-none", "No color", FG_MUTED, cx, move |t| t.set_color(i, None)));
                v
            }
            MenuTarget::Dbs => self
                .dbs
                .clone()
                .into_iter()
                .map(|(n, keys)| {
                    let label = format!("{} db{n}  ·  {keys} keys", if n == self.db { "●" } else { " " });
                    self.menu_item(&format!("db-{n}"), &label, if n == self.db { ACCENT } else { FG }, cx, move |t| {
                        if t.db != n {
                            t.select_db(n);
                        }
                    })
                })
                .collect(),
            MenuTarget::Db(n) => vec![
                self.menu_item("db-reload", "Reload", FG, cx, move |t| {
                    if t.db == n {
                        t.reload_current_db();
                    } else {
                        t.refresh_counts();
                    }
                }),
                self.menu_item("db-open", "Open this database", FG, cx, move |t| {
                    if t.db != n {
                        t.select_db(n);
                    }
                }),
                self.menu_item("db-export", "Export keys…", FG, cx, move |t| {
                    if t.db != n {
                        t.select_db(n);
                    }
                    t.export_keys();
                }),
                self.menu_item("db-import-keys", "Import keys…", FG, cx, move |t| {
                    if t.db != n {
                        t.select_db(n);
                    }
                    t.prompt = Some((PromptKind::ImportKeys, "~/Downloads/".into()));
                    t.set_focus(Focus::Prompt);
                }),
                self.menu_item("db-import-cmd", "Import commands…", FG, cx, move |t| {
                    if t.db != n {
                        t.select_db(n);
                    }
                    t.prompt = Some((PromptKind::ImportCmds, "~/".into()));
                    t.set_focus(Focus::Prompt);
                }),
                self.menu_item("db-flush", "Flush DB…", DANGER, cx, move |t| {
                    t.confirm = Some(Confirm {
                        title: format!("Flush db{n}"),
                        body: format!("This deletes EVERY key in db{n} ({} keys) of {}. It cannot be undone.", t.dbs.iter().find(|d| d.0 == n).map_or(0, |d| d.1), connections::label(&t.urls[t.cur])),
                        word: "FLUSH",
                        typed: String::new(),
                        action: ConfirmAction::FlushDb(n),
                    });
                    t.set_focus(Focus::Confirm);
                }),
            ],
            MenuTarget::Key(k) => {
                let (k1, k2, k3, k4) = (k.clone(), k.clone(), k.clone(), k);
                let k5 = k1.clone();
                let bulk = self.sel.len() > 1 && self.sel.contains(&k1);
                let n = self.sel.len();
                let mut items = vec![
                    self.menu_item("key-reload", "Reload", FG, cx, move |t| {
                        t.select(&k5);
                        t.status = format!("reloaded {k5}");
                    }),
                    self.menu_item("key-edit", "Edit / add value", FG, cx, move |t| {
                        t.select(&k1);
                        let pre = t.edit_prefill(&k1);
                        t.open_prompt(Action::Add, pre);
                    }),
                    self.menu_item("key-rename", "Rename", FG, cx, move |t| {
                        t.select(&k2);
                        t.open_prompt(Action::Rename, k2.clone());
                    }),
                    self.menu_item("key-ttl", "Set TTL", FG, cx, move |t| {
                        t.select(&k3);
                        let ttl = t.details.get(&k3).and_then(|d| d.ttl).map(|v| v.to_string()).unwrap_or_default();
                        t.open_prompt(Action::Ttl, ttl);
                    }),
                    self.menu_item("key-delete", "Delete…", DANGER, cx, move |t| {
                        t.select(&k4);
                        t.confirm_delete = true; // the Delete button now asks "Confirm delete?"
                    }),
                ];
                if bulk {
                    // several keys are ticked and this one is among them: offer the bulk delete first
                    items.insert(
                        0,
                        self.menu_item("key-bulk", &format!("Delete {n} selected…"), DANGER, cx, |t| {
                            t.confirm_bulk = true;
                            t.status = format!("click Delete in the selection bar to remove {} keys", t.sel.len());
                        }),
                    );
                }
                items
            }
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // backdrop: any click outside the menu closes it
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { this.menu = None; cx.notify(); }))
                .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| { this.menu = None; cx.notify(); }))
                .child(
                    div()
                        .absolute()
                        .left(pos.x)
                        .top(pos.y)
                        .w(px(190.))
                        .py_1()
                        .rounded_md()
                        .bg(rgb(BG))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .shadow_lg()
                        .occlude()
                        .children(items),
                )
                .into_any_element(),
        )
    }

    /// Left source list: connections, then the databases of the selected one with their key counts.
    fn source_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let many = self.urls.len() > 1;
        let section = |t: &'static str| div().px_3().pt_3().pb_1().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(t);
        let conns = self.urls.iter().enumerate().map(|(i, url)| {
            let on = i == self.cur;
            let c = if !on { 0x94A3B8 } else if self.con.is_some() { OK } else { DANGER };
            div()
                .id(SharedString::from(format!("conn-{i}")))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .mx_2()
                .px_2()
                .py(px(5.))
                .rounded_md()
                .text_color(rgb(if on { SEL_FG } else { FG }))
                .when(on, |d| d.bg(rgb(SEL)))
                .hover(|d| d.bg(rgb(if on { SEL } else { MUTED })))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.menu = Some((ev.position, MenuTarget::Conn(i)));
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.cur != i || this.con.is_none() {
                        this.connect(i);
                    }
                    cx.notify();
                }))
                .child(div().size(px(8.)).rounded_full().bg(rgb(c)))
                .child(div().flex_1().child(connections::display_name(url, &self.meta[i])))
                .when_some(self.meta[i].color, |d, col| d.child(div().w(px(4.)).h(px(16.)).rounded_sm().bg(rgb(col))))
                .when(many, |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("conn-x-{i}")))
                            .text_color(rgb(FG_MUTED))
                            .hover(|d| d.text_color(rgb(DANGER)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_connection(i);
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                })
        });
        let add = div()
            .id("conn-add")
            .cursor_pointer()
            .mx_2()
            .px_2()
            .py(px(5.))
            .rounded_md()
            .text_color(rgb(ACCENT))
            .hover(|d| d.bg(rgb(MUTED)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.prompt = Some((PromptKind::NewConnection, "redis://".into()));
                this.set_focus(Focus::Prompt);
                cx.notify();
            }))
            .child("+ Add connection");
        div()
            .w(px(210.))
            .flex()
            .flex_col()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(section("CONNECTIONS"))
            .children(conns)
            .child(add)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .px_2()
                    .pt_3()
                    .child(btn("open-settings", "Settings", FG).on_click(cx.listener(|this, _, _, cx| {
                        this.open_page(Page::Settings);
                        cx.notify();
                    })))
                    .child(btn("open-history", "History", FG).on_click(cx.listener(|this, _, _, cx| {
                        this.open_page(Page::History);
                        cx.notify();
                    }))),
            )
            .into_any_element()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.active.is_none() && self.page == Page::Info;
        let info_tab = div()
            .id("tab-info")
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py(px(6.))
            .border_r_1()
            .border_color(rgb(BORDER))
            .text_size(px(12.))
            .text_color(rgb(if on { FG } else { FG_MUTED }))
            .when(on, |d| d.bg(rgb(BG)).border_b_2().border_color(rgb(ACCENT)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.page = Page::Info;
                this.active = None;
                this.confirm_delete = false;
                this.sync_editors();
                cx.notify();
            }))
            .child(format!("ⓘ {}", connections::display_name(&self.urls[self.cur], &self.meta[self.cur])))
            .into_any_element();
        let mut tabs = vec![info_tab];
        tabs.extend(self.extra.iter().map(|&p| {
            let on = self.active.is_none() && self.page == p;
            div()
                .id(SharedString::from(format!("tab-page-{}", p.title())))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py(px(6.))
                .border_r_1()
                .border_color(rgb(BORDER))
                .text_size(px(12.))
                .text_color(rgb(if on { FG } else { FG_MUTED }))
                .when(on, |d| d.bg(rgb(BG)).border_b_2().border_color(rgb(ACCENT)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = p;
                    this.active = None;
                    cx.notify();
                }))
                .child(p.title())
                .child(
                    div()
                        .id(SharedString::from(format!("close-page-{}", p.title())))
                        .text_color(rgb(FG_MUTED))
                        .hover(|d| d.text_color(rgb(DANGER)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_page(p);
                            cx.notify();
                        }))
                        .child("✕"),
                )
                .into_any_element()
        }));
        tabs.extend(self.open
            .iter()
            .map(|name| {
                let on = self.active.as_deref() == Some(name.as_str());
                let (n1, n2) = (name.clone(), name.clone());
                div()
                    .id(SharedString::from(format!("tab-{name}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py(px(6.))
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .font_family(MONO)
                    .text_size(px(12.))
                    .text_color(rgb(if on { FG } else { FG_MUTED }))
                    .when(on, |d| d.bg(rgb(BG)).border_b_2().border_color(rgb(ACCENT)))
                    .on_mouse_down(MouseButton::Right, cx.listener({
                        let n = n1.clone();
                        move |this, ev: &MouseDownEvent, _, cx| {
                            this.menu = Some((ev.position, MenuTarget::Key(n.clone())));
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select(&n1);
                        cx.notify();
                    }))
                    .child(name.clone())
                    .child(
                        div()
                            .id(SharedString::from(format!("close-{name}")))
                            .text_color(rgb(FG_MUTED))
                            .hover(|d| d.text_color(rgb(DANGER)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_tab(&n2);
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>());
        tabs
    }

    fn tree(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        key_tree::flatten(&self.tree, &self.settings.delimiter, &self.expanded)
            .into_iter()
            .map(|r| {
                let kname = r.key.clone();
                let ticked = if self.sel.is_empty() {
                    false
                } else if let Some(k) = &kname {
                    self.sel.contains(k)
                } else {
                    let inside = key_tree::folder_keys(&self.keys, &r.path, &self.settings.delimiter);
                    !inside.is_empty() && inside.iter().all(|k| self.sel.contains(k))
                };
                let on = (kname.is_some() && kname == self.active) || ticked;
                let path = r.path.clone();
                let open_folder = self.expanded.contains(&r.path);
                div()
                    .id(SharedString::from(format!("row-{}", r.path)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(12. + 14. * r.depth as f32))
                    .pr_3()
                    .py(px(4.))
                    .text_color(rgb(if on { SEL_FG } else { FG }))
                    .when(on, |d| d.bg(rgb(SEL)))
                    .hover(|d| d.bg(rgb(if on { SEL } else { MUTED })))
                    .on_mouse_down(MouseButton::Right, cx.listener({
                        let k = r.key.clone();
                        move |this, ev: &MouseDownEvent, _, cx| {
                            if let Some(k) = &k {
                                this.menu = Some((ev.position, MenuTarget::Key(k.clone())));
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        let m = ev.modifiers();
                        if m.platform || m.control || m.shift {
                            this.click_select(kname.as_deref(), &path, m.shift);
                            cx.notify();
                            return;
                        }
                        this.clear_selection();
                        if let Some(k) = &kname {
                            this.select(k);
                        }
                        if r.folder && !this.expanded.remove(&path) {
                            this.expanded.insert(path.clone());
                        }
                        cx.notify();
                    }))
                    .when(!self.sel.is_empty(), |d| d.child(div().w(px(14.)).text_color(rgb(ACCENT)).child(if ticked { "☑" } else { "☐" })))
                    .child(div().w(px(10.)).text_color(rgb(FG_MUTED)).child(if r.folder {
                        if open_folder { "▾" } else { "▸" }
                    } else {
                        ""
                    }))
                    .when_some(r.key.as_ref().and_then(|k| self.kinds.get(k)), |d, kind| d.child(badge(kind)))
                    .child(div().flex_1().font_family(MONO).text_size(px(12.)).child(r.label.clone()))
                    .when(r.folder, |d| {
                        d.child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(r.count.to_string()))
                    })
                    .into_any_element()
            })
            .collect()
    }

    /// The main area when no key is open: the connection info or one of the special pages.
    fn page_view(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.page {
            Page::Info => self.info_page(cx),
            Page::Slow => self.slow_page(cx),
            Page::Memory => self.memory_page(cx),
            Page::Settings => self.settings_page(cx),
            Page::History => self.history_page(cx),
        }
    }

    fn info_page(&self, cx: &mut Context<Self>) -> AnyElement {
            let name = connections::display_name(&self.urls[self.cur], &self.meta[self.cur]);
            let rows = self.info.iter().enumerate().map(|(i, (k, v))| {
                div()
                    .flex()
                    .px_3()
                    .py(px(6.))
                    .bg(rgb(if i % 2 == 1 { ZEBRA } else { BG }))
                    .child(div().w(px(220.)).text_color(rgb(FG_MUTED)).child(k.clone()))
                    .child(div().flex_1().font_family(MONO).child(v.clone()))
            });
        div()
                .flex_1()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(div().size(px(9.)).rounded_full().bg(rgb(if self.con.is_some() { OK } else { DANGER })))
                        .child(div().flex_1().text_size(px(14.)).child(format!("{name} · db{}", self.db)))
                        .child(btn("info-reload", "Reload", FG).on_click(cx.listener(|this, _, _, cx| {
                            this.reload_current_db();
                            cx.notify();
                        }))),
                )
                .child(div().id("info-rows").flex_1().overflow_y_scroll().children(rows))
                .child(div().px_3().py_2().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(if self.con.is_some() { "Select a key to see its value. Right-click a connection, database or key for more actions." } else { "Not connected. Click the connection to connect." }))
                .into_any_element()
    }

    /// Title bar of a special page with its buttons.
    fn page_head(&self, title: String, buttons: Vec<AnyElement>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(div().flex_1().text_size(px(14.)).child(title))
            .children(buttons)
    }

    fn table_row(&self, i: usize, cells: Vec<(f32, String, bool)>) -> Div {
        let mut r = div().flex().px_3().py(px(5.)).bg(rgb(if i % 2 == 1 { ZEBRA } else { BG })).font_family(MONO).text_size(px(12.));
        for (w, text, muted) in cells {
            let c = div().text_color(rgb(if muted { FG_MUTED } else { FG })).child(text);
            r = r.child(if w > 0.0 { c.w(px(w)).flex_none() } else { c.flex_1() });
        }
        r
    }

    fn slow_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.slow.iter().enumerate().map(|(i, e)| {
            self.table_row(i, vec![(60., e.id.to_string(), true), (90., hhmmss(e.at), true), (110., format!("{:.2} ms", e.micros as f64 / 1000.0), false), (0., e.command.chars().take(300).collect(), false)])
        });
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(self.page_head(
                format!("Slow Query · {} entries (threshold: slowlog-log-slower-than)", self.slow.len()),
                vec![
                    btn("slow-reload", "Reload", FG).on_click(cx.listener(|this, _, _, cx| {
                        this.load_slow();
                        cx.notify();
                    })).into_any_element(),
                    btn("slow-reset", "Reset log", DANGER).on_click(cx.listener(|this, _, _, cx| {
                        let out = this.run(&["SLOWLOG".into(), "RESET".into()]);
                        this.load_slow();
                        this.status = format!("SLOWLOG RESET: {out}");
                        cx.notify();
                    })).into_any_element(),
                ],
            ))
            .child(self.table_row(1, vec![(60., "ID".into(), true), (90., "Time UTC".into(), true), (110., "Duration".into(), true), (0., "Command".into(), true)]).bg(rgb(CARD)))
            .child(div().id("slow-rows").flex_1().overflow_y_scroll().children(rows))
            .into_any_element()
    }

    fn memory_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.mem.as_ref() else {
            return div().flex_1().p_3().text_color(rgb(FG_MUTED)).child("No data yet. Press Analyze.").into_any_element();
        };
        let group = |title: &str, g: &[memory::Group]| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().px_3().py(px(5.)).bg(rgb(CARD)).border_b_1().border_color(rgb(BORDER)).text_size(px(11.)).text_color(rgb(FG_MUTED)).child(title.to_string()))
                .children(g.iter().take(12).enumerate().map(|(i, x)| self.table_row(i, vec![(0., x.name.clone(), false), (90., format_bytes(x.bytes as i64), false), (60., x.keys.to_string(), true)])))
        };
        let top = r.top.iter().enumerate().map(|(i, (k, t, b))| self.table_row(i, vec![(0., k.clone(), false), (70., t.clone(), true), (90., format_bytes(*b as i64), false)]));
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(self.page_head(
                format!("Memory · {} keys · {} in total (MEMORY USAGE of the loaded keys)", r.keys, format_bytes(r.total as i64)),
                vec![btn("mem-run", "Analyze again", FG).on_click(cx.listener(|this, _, _, cx| {
                    this.run_memory();
                    cx.notify();
                })).into_any_element()],
            ))
            .child(div().flex().child(group("By type · bytes · keys", &r.by_type)).child(group("By prefix · bytes · keys", &r.by_prefix)))
            .child(div().px_3().py(px(5.)).bg(rgb(CARD)).border_y_1().border_color(rgb(BORDER)).text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Biggest keys"))
            .child(div().id("mem-top").flex_1().overflow_y_scroll().children(top))
            .into_any_element()
    }

    fn settings_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let input = |id: &'static str, label: &str, hint: &str, text: &str, focus: Focus, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(px(12.)).child(label.to_string()))
                .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(hint.to_string()))
                .child(
                    div()
                        .id(id)
                        .w(px(260.))
                        .cursor_text()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.click_focus(focus);
                            cx.notify();
                        }))
                        .child(self.ifield(focus, text, "", cx)),
                )
        };
        let err = settings::validate(&self.set_delim, &self.set_max).err();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(self.page_head("Settings".into(), vec![]))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_4()
                    .child(input("set-delim", "Key delimiter", "Keys are grouped into folders on this text (1 to 3 characters).", &self.set_delim, Focus::SetDelim, cx))
                    .child(input("set-max", "Max keys per search", "Loading stops here; narrow the search for more. 100 to 20000. Applies on the next reload.", &self.set_max, Focus::SetMax, cx))
                    .children(err.map(|e| div().text_size(px(11.)).text_color(rgb(DANGER)).child(e)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(btn("set-save", "Save", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                                this.save_settings();
                                cx.notify();
                            })))
                            .child(btn("set-default", "Defaults", FG).on_click(cx.listener(|this, _, _, cx| {
                                let d = settings::Settings::default();
                                this.set_delim = d.delimiter;
                                this.set_max = d.max_keys.to_string();
                                cx.notify();
                            }))),
                    ),
            )
            .into_any_element()
    }

    fn history_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.ops.iter().rev().enumerate().map(|(i, (t, c, r))| {
            self.table_row(i, vec![(80., t.clone(), true), (0., c.chars().take(200).collect(), false), (240., r.chars().take(60).collect(), true)])
        });
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(self.page_head(
                format!("History · {} write operations in this session (UTC)", self.ops.len()),
                vec![btn("hist-clear", "Clear", FG).on_click(cx.listener(|this, _, _, cx| {
                    this.ops.clear();
                    cx.notify();
                })).into_any_element()],
            ))
            .child(div().id("hist-rows").flex_1().overflow_y_scroll().children(rows))
            .into_any_element()
    }

    fn value_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((name, k)) = self.active.as_ref().and_then(|n| self.details.get(n).map(|d| (n.clone(), d))) else {
            return self.page_view(cx);
        };
        let kind = k.kind.clone();
        let ttl = k.ttl;
        let total = k.total;
        let can_add = !kind.is_empty() && kind != "none";
        let prompt_bar = self.prompt.as_ref().filter(|(pk, _)| !pk.is_connection()).map(|(pk, text)| {
            let label = match pk {
                PromptKind::NewConnection | PromptKind::EditConnection(_) | PromptKind::NameConnection(_) | PromptKind::ImportKeys | PromptKind::ImportCmds => "Connection URL".to_string(),
                PromptKind::Act(Action::Rename) => "New name".to_string(),
                PromptKind::Act(Action::Ttl) => "TTL seconds (empty or -1 = no expiry)".to_string(),
                PromptKind::Act(Action::Add) => match kind.as_str() {
                    "hash" | "stream" => "field value".to_string(),
                    "zset" => "member score".to_string(),
                    _ => "value".to_string(),
                },
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(label))
                .child(self.ifield(Focus::Prompt, text, "", cx).flex_1())
                .children(matches!(pk, PromptKind::Act(Action::Ttl)).then(|| commands::parse_ttl(text).err()).flatten().map(|e| div().text_size(px(11.)).text_color(rgb(DANGER)).child(e)))
                .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Enter = apply · Esc = cancel"))
        });
        let rows = k.rows.iter().enumerate().map(|(i, (f, v))| {
            // Only prefill when editing is lossless; otherwise the row is not editable here.
            let editable = match kind.as_str() {
                "string" => (total as usize) <= redis_client::MAX_BYTES && !v.contains('\u{FFFD}') && !v.ends_with(redis_client::CLIPPED),
                "hash" | "zset" => {
                    !f.is_empty()
                        && !f.contains(char::is_whitespace)
                        && !f.contains('\u{FFFD}')
                        && !v.contains('\u{FFFD}')
                        && !f.ends_with(redis_client::CLIPPED)
                        && !v.ends_with(redis_client::CLIPPED)
                }
                "stream" => false,
                "json" => !v.starts_with("(too large") && serde_json::from_str::<serde_json::Value>(v).is_ok(),
                _ => true,
            };
            let prefill = match kind.as_str() {
                "hash" | "zset" => format!("{f} {v}"),
                "string" => v.clone(),
                "json" => commands::compact_json(v).unwrap_or_default(),
                _ => String::new(),
            };
            div()
                .id(SharedString::from(format!("val-{i}")))
                .cursor_pointer()
                .flex()
                .px_3()
                .py(px(6.))
                .border_b_1()
                .border_color(rgb(BORDER))
                .text_size(px(12.))
                .font_family(MONO)
                .bg(rgb(if i % 2 == 1 { ZEBRA } else { BG }))
                .hover(|d| d.bg(rgb(MUTED)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !editable {
                        this.status = "this value cannot be edited here without losing data (too large, binary, spaced field or stream)".into();
                    } else if !matches!(this.prompt, Some((pk, _)) if pk.is_connection()) {
                        this.open_prompt(Action::Add, prefill.clone());
                    }
                    cx.notify();
                }))
                .child(div().w(px(180.)).text_color(rgb(FG_MUTED)).child(f.clone()))
                .child(div().flex_1().children(v.split('\n').map(|l| div().min_h(px(15.)).child(l.to_string())).collect::<Vec<_>>()))
        })
        .collect::<Vec<_>>();
        let _ = ttl; // the TTL lives in `ttl_edit` (loaded when the key is selected)
        let editor = self.has_editor();
        let size = if kind == "string" { format_bytes(total) } else { format!("{total} items") };
        let copy_text = if editor { self.value_edit.clone() } else { k.rows.iter().map(|(f, v)| if v.is_empty() { f.clone() } else { format!("{f}\t{v}") }).collect::<Vec<_>>().join("\n") };
        let ttl_err = commands::parse_ttl(&self.ttl_edit).err();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(badge(&kind))
            .child(div().flex_1().font_family(MONO).text_size(px(14.)).child(name))
            .when(can_add, |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("TTL"))
                    .child(
                        div()
                            .id("ttl-field")
                            .w(px(96.))
                            .cursor_text()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.click_focus(Focus::KeyTtl);
                                cx.notify();
                            }))
                            .child(self.ifield(Focus::KeyTtl, &self.ttl_edit, "-1", cx)),
                    )
                    .child(btn("ttl-apply", "✓", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                        this.apply_ttl();
                        cx.notify();
                    })))
                    .child(btn("ttl-reset", "↺", FG).on_click(cx.listener(|this, _, _, cx| {
                        this.sync_editors();
                        cx.notify();
                    })))
                    .child(btn("rename", "Rename", FG).on_click(cx.listener(|this, _, _, cx| {
                        let name = this.active.clone().unwrap_or_default();
                        this.open_prompt(Action::Rename, name);
                        cx.notify();
                    })))
                    .when(!editor, |d| {
                        d.child(btn("add", "Add / edit", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                            this.open_prompt(Action::Add, String::new());
                            cx.notify();
                        })))
                    })
                    .child(btn("refresh", "⟳", FG).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(k) = this.active.clone() {
                            this.select(&k);
                            this.status = format!("reloaded {k}");
                        }
                        cx.notify();
                    })))
                    .child(
                        btn("delete", if self.confirm_delete { "Confirm delete?" } else { "Delete" }, DANGER)
                            .when(self.confirm_delete, |d| d.bg(rgb(DANGER)).text_color(rgb(0xFFFFFF)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.confirm_delete {
                                    this.delete_active();
                                } else {
                                    this.confirm_delete = true;
                                }
                                cx.notify();
                            })),
                    )
            });
        let body: AnyElement = if editor {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py(px(6.))
                        .bg(rgb(CARD))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Value"))
                        .child(btn("view-text", "Text", FG).on_click(cx.listener(|this, _, _, cx| {
                            if this.hex {
                                this.sync_editors();
                            }
                            cx.notify();
                        })))
                        .child(btn("view-hex", "Hex", FG).on_click(cx.listener(|this, _, _, cx| {
                            if !this.hex {
                                this.value_edit = commands::hex_dump(&this.value_edit);
                                this.hex = true;
                                this.caret = None;
                            }
                            cx.notify();
                        })))
                        .child(btn("fmt-json", "Format JSON", FG).on_click(cx.listener(|this, _, _, cx| {
                            this.value_edit = commands::pretty_json(&this.value_edit);
                            this.caret = None;
                            cx.notify();
                        })))
                        .child(btn("min-json", "Minify", FG).on_click(cx.listener(|this, _, _, cx| {
                            if let Ok(c) = commands::compact_json(&this.value_edit) {
                                this.value_edit = c;
                            }
                            this.caret = None;
                            cx.notify();
                        })))
                        .child(div().px_2().py(px(1.)).rounded_sm().bg(rgb(SEL)).text_size(px(11.)).text_color(rgb(SEL_FG)).child(format!("Size: {size}")))
                        .child(btn("copy", "Copy", FG).on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_text.clone()));
                        })))
                        .child(div().flex_1())
                        .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Cmd/Ctrl+S = save"))
                        .child(btn("save", "Save", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                            this.save_value();
                            cx.notify();
                        }))),
                )
                .child(
                    div()
                        .id("value-editor")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_3()
                        .cursor_text()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.click_focus(Focus::KeyValue);
                            cx.notify();
                        }))
                        .child(self.ifield(Focus::KeyValue, &self.value_edit, "", cx).min_h(px(220.))),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py(px(5.))
                        .bg(rgb(CARD))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(11.))
                        .text_color(rgb(FG_MUTED))
                        .child(div().w(px(180.)).child(match kind.as_str() {
                            "list" => "Index",
                            "zset" => "Member",
                            "set" => "Member",
                            "string" => "Key",
                            "json" => "Path",
                            _ => "Field",
                        }))
                        .child(div().flex_1().child(if kind == "zset" { "Score" } else { "Value" }))
                        .child(div().px_2().py(px(1.)).rounded_sm().bg(rgb(SEL)).text_color(rgb(SEL_FG)).child(format!("Size: {size}")))
                        .child(btn("copy", "Copy", FG).on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_text.clone()));
                        }))),
                )
                .child(div().id("rows").flex_1().overflow_y_scroll().children(rows))
                .into_any_element()
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(header)
            .children(ttl_err.map(|e| div().px_3().py(px(2.)).text_size(px(11.)).text_color(rgb(DANGER)).child(e)))
            .children(prompt_bar)
            .child(body)
            .into_any_element()
    }
}

impl Render for Root {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ok = self.con.is_some();
        let label = connections::label(&self.urls[self.cur]);
        let detail = self.active.as_ref().and_then(|n| self.details.get(n));
        let inspector = detail.map(|k| {
            div()
                .w(px(180.))
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(rgb(BORDER))
                .child(div().px_3().py_2().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("INSPECTOR"))
                .child(meta("Type", k.kind.clone()))
                .child(meta("TTL", k.ttl.map_or("no expiry".into(), |t| format!("{t}s"))))
                .child(meta("Items", if k.total as usize > k.rows.len() { format!("{} of {}", k.rows.len(), k.total) } else { k.total.to_string() }))
        });

        // console strip at the bottom, same light surface as the rest: scrolling output, inline prompt, history
        let focused = self.focus == Focus::Console;
        let small = |id: &'static str, t: &'static str| {
            div().id(id).cursor_pointer().px_2().py(px(1.)).rounded_sm().text_size(px(11.)).text_color(rgb(CON_MUTED)).hover(|d| d.bg(rgb(MUTED)).text_color(rgb(SEL_FG))).child(t)
        };
        let handle = div()
            .id("console-resize")
            .h(px(6.))
            .w_full()
            .cursor_row_resize()
            .hover(|d| d.bg(rgb(SEL)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if this.console {
                    this.drag = Some((f32::from(ev.position.y), this.console_h));
                }
                cx.notify();
            }));
        let console = div()
            .bg(rgb(CON_BG))
            .border_t_1()
            .border_color(rgb(BORDER))
            .when(self.console, |d| d.child(handle))
            .text_color(rgb(CON_FG))
            .font_family(MONO)
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .py(px(4.))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .id("console-toggle")
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(CON_MUTED))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.console = !this.console;
                                cx.notify();
                            }))
                            .child(if self.console { "▾ Console" } else { "▸ Console" }),
                    )
                    .child(div().flex_1().px_3().text_size(px(11.)).text_color(rgb(CON_MUTED)).child(self.status.clone()))
                    .when(self.console, |d| {
                        d.child(small("console-clear", "Clear").on_click(cx.listener(|this, _, _, cx| {
                            this.clear_console();
                            cx.notify();
                        })))
                        .child(small("console-hide", "Hide ✕").on_click(cx.listener(|this, _, _, cx| {
                            this.console = false;
                            cx.notify();
                        })))
                    }),
            )
            .when(self.console, |d| {
                let prompt = format!("{} db{} ›", label, self.db);
                d.child(
                    div()
                        .h(px(self.console_h))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("console-out")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&self.console_scroll)
                                .px_3()
                                .py_2()
                                .children(if self.console_out.is_empty() {
                                    vec![div().text_color(rgb(CON_MUTED)).child("Type a Redis command: PING · SET k v · HGETALL k · INFO.   ↑/↓ history · Ctrl+L clear · Cmd/Ctrl+J hide".to_string())]
                                } else {
                                    self.console_out
                                        .iter()
                                        .map(|l| {
                                            let (text, color) = match l {
                                                ConsoleLine::Cmd(t) => (format!("› {t}"), l.color()),
                                                ConsoleLine::Out(t) | ConsoleLine::Err(t) => (t.clone(), l.color()),
                                            };
                                            div().min_h(px(16.)).text_color(rgb(color)).when(matches!(l, ConsoleLine::Cmd(_)), |d| d.pt(px(4.))).child(text)
                                        })
                                        .collect()
                                }),
                        )
                        .child(
                            div()
                                .id("console-input")
                                .cursor_text()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py(px(5.))
                                .bg(rgb(CON_FIELD))
                                .border_t_1()
                                .border_color(rgb(BORDER))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.click_focus(Focus::Console);
                                    cx.notify();
                                }))
                                .child(div().text_color(rgb(if ok { CON_PROMPT } else { CON_ERR })).child(prompt))
                                .child(
                                    self.ifield(Focus::Console, &self.console_in, if ok { "command…" } else { "(not connected)" }, cx)
                                        .flex_1()
                                        .px_0()
                                        .py_0()
                                        .bg(rgb(CON_FIELD))
                                        .border_0()
                                        .text_color(rgb(if self.console_in.is_empty() && !focused { CON_MUTED } else { CON_FG })),
                                ),
                        ),
                )
            });

        let tree_prompt = match &self.prompt {
            Some((pk, text)) if pk.is_connection() => Some(
                div()
                    .p_2()
                    .bg(rgb(PANEL))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(match pk { PromptKind::EditConnection(_) => "Edit connection URL · Enter = save · Esc = cancel", PromptKind::NameConnection(_) => "Connection name (empty = show the address) · Enter = save · Esc = cancel", PromptKind::ImportKeys => "Import keys: path of a redis-manager export (.json), ~/ works · Enter = import (keys that exist are kept) · Esc = cancel", PromptKind::ImportCmds => "Import commands: path of a text file with one Redis command per line · Enter = run · Esc = cancel", _ => "Connection URL · Enter = add · Esc = cancel" }))
                    .child(self.ifield(Focus::Prompt, &connections::mask(text), "", cx)),
            ),
            _ => None,
        };

        let titlebar = cfg!(target_os = "macos").then(|| {
            div()
                .h(px(30.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(PANEL))
                .border_b_1()
                .border_color(rgb(BORDER))
                .text_size(px(12.))
                .text_color(rgb(FG_MUTED))
                .child(format!("Redis Manager — {label} · db{}", self.db))
        });

        div()
            .id("root")
            .relative()
            .track_focus(&self.fh)
            .on_key_down(cx.listener(|this, ev, _, cx| this.on_key(ev, cx)))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                if let Some(f) = this.drag_sel {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        if let Some(i) = this.index_under(f, ev.position, window) {
                            this.caret = Some(i);
                            cx.notify();
                        }
                    } else {
                        this.drag_sel = None;
                    }
                }
                if let Some((y0, h0)) = this.drag {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        // dragging up makes the console taller
                        this.console_h = (h0 + (y0 - f32::from(ev.position.y))).clamp(80.0, 640.0);
                        cx.notify();
                    } else {
                        this.drag = None;
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.drag_sel = None;
                if this.drag.take().is_some() {
                    cx.notify();
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .text_size(px(13.))
            .children(titlebar)
            .children(tree_prompt)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.source_list(cx))
                    .child(
                        div()
                            .w(px(280.))
                            .flex()
                            .flex_col()
                            .bg(rgb(CARD))
                            .border_r_1()
                            .border_color(rgb(BORDER))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_2()
                                    .bg(rgb(PANEL))
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    // row 1: database select + New key (like the reference app)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("db-select")
                                                    .flex_1()
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_md()
                                                    .bg(rgb(BG))
                                                    .border_1()
                                                    .border_color(rgb(BORDER))
                                                    .text_size(px(12.))
                                                    .hover(|d| d.bg(rgb(MUTED)))
                                                    .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                                        if this.con.is_some() {
                                                            this.menu = Some((ev.position, MenuTarget::Db(this.db)));
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                                                        if this.con.is_some() {
                                                            this.menu = Some((ev.position(), MenuTarget::Dbs));
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(div().flex_1().font_family(MONO).child(format!(
                                                        "db{}  ·  {} keys",
                                                        self.db,
                                                        self.dbs.iter().find(|d| d.0 == self.db).map_or(self.keys.len(), |d| d.1)
                                                    )))
                                                    .child(div().text_color(rgb(FG_MUTED)).child("▾")),
                                            )
                                            .child(btn("new-key", "+ Key", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                                                if this.con.is_some() {
                                                    this.newkey = Some(NewKeyForm::default());
                                                    this.prompt = None;
                                                    this.set_focus(Focus::NewKeyName);
                                                }
                                                cx.notify();
                                            }))),
                                    )
                                    // row 2: search
                                    .child(
                                        div()
                                            .id("search")
                                            .cursor_text()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.click_focus(Focus::Search);
                                                cx.notify();
                                            }))
                                            .child(self.ifield(Focus::Search, &self.search, "Search keys…", cx)),
                                    ),
                            )
                            .when(!self.sel.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .px_2()
                                        .py(px(5.))
                                        .bg(rgb(SEL))
                                        .border_b_1()
                                        .border_color(rgb(BORDER))
                                        .text_size(px(12.))
                                        .text_color(rgb(SEL_FG))
                                        .child(div().flex_1().child(format!("{} selected", self.sel.len())))
                                        .child(btn("sel-all", "All", FG).on_click(cx.listener(|this, _, _, cx| {
                                            this.sel = this.keys.iter().cloned().collect();
                                            this.confirm_bulk = false;
                                            cx.notify();
                                        })))
                                        .child(btn("sel-clear", "Clear", FG).on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_selection();
                                            cx.notify();
                                        })))
                                        .child(
                                            btn("sel-delete", "Delete", DANGER)
                                                .when(self.confirm_bulk, |d| d.bg(rgb(DANGER)).text_color(rgb(0xFFFFFF)))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.confirm_bulk {
                                                        this.delete_selected();
                                                    } else {
                                                        this.confirm_bulk = true;
                                                        this.status = format!("click Delete again to remove {} keys", this.sel.len());
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(if self.confirm_bulk { format!(" {}?", self.sel.len()) } else { String::new() }),
                                        ),
                                )
                            })
                            .child(div().id("tree").flex_1().overflow_y_scroll().children(self.tree(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .bg(rgb(BG))
                            .child(div().flex().bg(rgb(PANEL)).border_b_1().border_color(rgb(BORDER)).children(self.tabs(cx)))
                            .child(self.value_view(cx)),
                    )
                    .children(inspector),
            )
            .child(console)
            .children(self.menu_view(cx))
            .children(self.newkey_view(cx))
            .children(self.confirm_view(cx))
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // macOS: dark title bar that blends with the theme (the root view adds top padding for it)
                titlebar: Some(TitlebarOptions {
                    title: Some("Redis Manager".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: cfg!(target_os = "macos").then(|| point(px(13.), px(13.))),
                }),
                ..Default::default()
            },
            |window, cx| {
                let root = cx.new(Root::new);
                window.focus(&root.read(cx).fh);
                root
            },
        )
        .unwrap_or_else(|e| {
            eprintln!("redis-manager: cannot open a window: {e}");
            std::process::exit(1);
        });
        cx.activate(true);
    });
}
