mod commands;
mod connections;
mod key_tree;
mod redis_client;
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

const DELIM: &str = ":";
const MAX_CONSOLE_LINES: usize = 500;
const MAX_HISTORY: usize = 100;

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    Search,
    Console,
    Prompt,
    NewKeyName,
    NewKeyA,
    NewKeyB,
    NewKeyTtl,
}

#[derive(Clone, Copy, PartialEq)]
enum PromptKind {
    Act(Action),
    NewConnection,
    EditConnection(usize),
}

impl PromptKind {
    fn is_connection(self) -> bool {
        matches!(self, PromptKind::NewConnection | PromptKind::EditConnection(_))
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
    Key(String),
}

struct Root {
    fh: FocusHandle,
    urls: Vec<String>,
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
    prompt: Option<(PromptKind, String)>,
    confirm_delete: bool,
    focus: Focus,
    menu: Option<(Point<Pixels>, MenuTarget)>,
    newkey: Option<NewKeyForm>,
    /// Caret (char index) in the focused field; `None` = at the end. Reset whenever the focus changes.
    caret: Option<usize>,
    /// Every database of the server with its key count, and the selected one.
    dbs: Vec<(u32, usize)>,
    db: u32,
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

/// A text field drawn as a box. When focused, a thin caret bar is drawn at `caret` (a char index,
/// `None` = end). The bar is a 1.5 px element, not a character, so the text does not shift when it moves.
fn field(text: &str, placeholder: &str, focused: bool, caret: Option<usize>) -> Div {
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
    let at = caret.unwrap_or(usize::MAX).min(text.chars().count());
    let b = text.char_indices().nth(at).map_or(text.len(), |x| x.0);
    let caret_line = text[..b].matches('\n').count();
    let col = text[..b].rsplit('\n').next().map_or(0, |l| l.chars().count());
    let lines = text.split('\n').enumerate().map(|(i, line)| {
        let row = div().min_h(px(16.));
        if i != caret_line {
            return row.child(line.to_string());
        }
        let cb = line.char_indices().nth(col).map_or(line.len(), |x| x.0);
        let (l, r) = line.split_at(cb);
        let mut row = row.flex().flex_wrap().items_center();
        if !l.is_empty() {
            row = row.child(l.to_string());
        }
        row = row.child(div().w(px(1.5)).h(px(15.)).bg(rgb(ACCENT)));
        if !r.is_empty() {
            row = row.child(r.to_string());
        }
        row
    });
    base.children(lines.collect::<Vec<_>>())
}

impl Root {
    fn new(cx: &mut Context<Self>) -> Self {
        let urls = connections::load();
        let mut r = Root {
            fh: cx.focus_handle(),
            urls,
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
            prompt: None,
            confirm_delete: false,
            focus: Focus::None,
            menu: None,
            newkey: None,
            caret: None,
            dbs: vec![],
            db: 0,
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
        self.db = redis_client::url_db(&self.urls[idx]);
        self.dbs.clear();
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
        match redis_client::scan(c, &pat).and_then(|(keys, partial)| Ok((redis_client::kinds(c, &keys)?, keys, partial))) {
            Ok((kinds, keys, partial)) => {
                self.status = if partial { format!("{} keys (partial, narrow the search)", keys.len()) } else { format!("{} keys", keys.len()) };
                self.kinds = keys.iter().cloned().zip(kinds).collect();
                self.tree = key_tree::build(keys.iter().map(|k| k.as_str()), DELIM);
                self.keys = keys;
            }
            Err(e) => self.status = format!("scan failed: {e}"),
        }
        if let Ok(d) = redis_client::databases(c) {
            self.dbs = d;
        }
    }

    fn select_db(&mut self, n: u32) {
        let out = self.run(&["SELECT".into(), n.to_string()]);
        if out != "OK" {
            self.status = format!("SELECT {n}: {out}");
            return;
        }
        self.db = n;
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

    fn select(&mut self, key: &str) {
        self.load_details(key);
        if !self.open.iter().any(|k| k == key) {
            self.open.push(key.to_string());
        }
        self.active = Some(key.to_string());
        self.confirm_delete = false;
        self.prompt = None;
    }

    fn close_tab(&mut self, key: &str) {
        self.open.retain(|k| k != key);
        if self.active.as_deref() == Some(key) {
            self.active = self.open.last().cloned();
        }
    }

    fn run(&mut self, args: &[String]) -> String {
        match self.con.as_mut() {
            Some(c) => commands::exec(c, args),
            None => "(not connected)".into(),
        }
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
                let saved = connections::save(&self.urls);
                self.connect(self.urls.len() - 1);
                self.status = match saved {
                    Ok(()) => format!("connection saved · {}", self.status),
                    Err(e) => format!("connected, but not saved: {e}"),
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
                let saved = connections::save(&self.urls);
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
                            this.set_focus(focus);
                            cx.notify();
                        }))
                        .child(field(text, "", self.focus == focus, self.caret).when(tall, |d| d.min_h(px(140.)).items_start())),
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
    }

    fn clear_console(&mut self) {
        self.console_out.clear();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        match k.key.as_str() {
            "enter" if m.shift && matches!(self.focus, Focus::NewKeyA | Focus::NewKeyB) => self.edit_focused(Edit::Insert("\n")),
            "enter" => match self.focus {
                Focus::Search => self.reload_keys(),
                Focus::Console => self.submit_console(),
                Focus::Prompt => self.submit_prompt(),
                Focus::NewKeyName | Focus::NewKeyA | Focus::NewKeyB | Focus::NewKeyTtl => self.submit_newkey(),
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
            "l" if m.control => self.clear_console(),
            "k" if m.platform => self.clear_console(),
            "escape" => {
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
        let numeric = self.focus == Focus::NewKeyTtl || (self.focus == Focus::Prompt && matches!(self.prompt, Some((PromptKind::Act(Action::Ttl), _))));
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
            Focus::None => return,
        };
        let at = self.caret.unwrap_or(usize::MAX);
        // TTL inputs drop every character except digits and `-`, typed or pasted
        let cleaned;
        let e = match e {
            Edit::Insert(t) if numeric => {
                cleaned = commands::ttl_chars(t);
                if cleaned.is_empty() {
                    return;
                }
                Edit::Insert(&cleaned)
            }
            other => other,
        };
        self.caret = Some(text_edit::apply(buf, at, e));
    }

    fn set_focus(&mut self, f: Focus) {
        self.focus = f;
        self.caret = None;
    }

    fn remove_connection(&mut self, i: usize) {
        if self.urls.len() < 2 {
            self.status = "cannot remove the only connection".into();
            return;
        }
        let gone = self.urls.remove(i);
        connections::forget(&gone);
        let saved = connections::save(&self.urls);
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
                self.menu_item("conn-edit", "Edit connection", FG, cx, move |t| {
                    t.prompt = Some((PromptKind::EditConnection(i), t.urls[i].clone()));
                    t.set_focus(Focus::Prompt);
                }),
                self.menu_item("conn-remove", "Remove connection", DANGER, cx, move |t| t.remove_connection(i)),
            ],
            MenuTarget::Key(k) => {
                let (k1, k2, k3, k4) = (k.clone(), k.clone(), k.clone(), k);
                vec![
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
                ]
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
                .child(div().flex_1().child(connections::label(url)))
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
        let dbs = self.dbs.iter().map(|&(n, keys)| {
            let on = n == self.db;
            div()
                .id(SharedString::from(format!("db-{n}")))
                .cursor_pointer()
                .flex()
                .items_center()
                .mx_2()
                .px_2()
                .py(px(4.))
                .rounded_md()
                .font_family(MONO)
                .text_size(px(12.))
                .text_color(rgb(if on { SEL_FG } else if keys == 0 { 0x94A3B8 } else { FG }))
                .when(on, |d| d.bg(rgb(SEL)))
                .hover(|d| d.bg(rgb(if on { SEL } else { MUTED })))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.db != n {
                        this.select_db(n);
                    }
                    cx.notify();
                }))
                .child(div().flex_1().child(format!("db{n}")))
                .child(div().text_color(rgb(FG_MUTED)).child(keys.to_string()))
        });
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
            .child(section("DATABASES"))
            .child(div().id("dbs").flex_1().overflow_y_scroll().children(dbs))
            .into_any_element()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.open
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
            .collect()
    }

    fn tree(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        key_tree::flatten(&self.tree, DELIM, &self.expanded)
            .into_iter()
            .map(|r| {
                let kname = r.key.clone();
                let on = kname.is_some() && kname == self.active;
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(k) = &kname {
                            this.select(k);
                        }
                        if r.folder && !this.expanded.remove(&path) {
                            this.expanded.insert(path.clone());
                        }
                        cx.notify();
                    }))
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

    fn value_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((name, k)) = self.active.as_ref().and_then(|n| self.details.get(n).map(|d| (n.clone(), d))) else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(FG_MUTED))
                .child("Select a key")
                .into_any_element();
        };
        let kind = k.kind.clone();
        let ttl = k.ttl;
        let total = k.total;
        let can_add = !kind.is_empty() && kind != "none";
        let prompt_bar = self.prompt.as_ref().filter(|(pk, _)| !pk.is_connection()).map(|(pk, text)| {
            let label = match pk {
                PromptKind::NewConnection | PromptKind::EditConnection(_) => "Connection URL".to_string(),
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
                .child(field(text, "", true, self.caret).flex_1())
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
        });
        let ttl_text = ttl.map(|t| t.to_string()).unwrap_or_default();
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
                    .child(badge(&kind))
                    .child(div().flex_1().font_family(MONO).text_size(px(14.)).child(name))
                    .when(can_add, |d| {
                        d.child(btn("rename", "Rename", FG).on_click(cx.listener(|this, _, _, cx| {
                            let name = this.active.clone().unwrap_or_default();
                            this.open_prompt(Action::Rename, name);
                            cx.notify();
                        })))
                        .child(btn("ttl", "TTL", FG).on_click(cx.listener(move |this, _, _, cx| {
                            this.open_prompt(Action::Ttl, ttl_text.clone());
                            cx.notify();
                        })))
                        .child(btn("add", "Add / edit", ACCENT).on_click(cx.listener(|this, _, _, cx| {
                            this.open_prompt(Action::Add, String::new());
                            cx.notify();
                        })))
                        .child(
                            btn("delete", if self.confirm_delete { "Confirm delete?" } else { "Delete" }, DANGER)
                                .when(self.confirm_delete, |d| d.bg(rgb(MUTED)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.confirm_delete {
                                        this.delete_active();
                                    } else {
                                        this.confirm_delete = true;
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(prompt_bar)
            .child(
                div()
                    .flex()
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
                    .child(div().flex_1().child(if kind == "zset" { "Score" } else { "Value" })),
            )
            .child(div().id("rows").flex_1().overflow_y_scroll().children(rows))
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
                                    this.set_focus(Focus::Console);
                                    cx.notify();
                                }))
                                .child(div().text_color(rgb(if ok { CON_PROMPT } else { CON_ERR })).child(prompt))
                                .child(
                                    field(&self.console_in, if ok { "command…" } else { "(not connected)" }, focused, self.caret)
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
                    .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child(if matches!(pk, PromptKind::EditConnection(_)) { "Edit connection URL · Enter = save · Esc = cancel" } else { "Connection URL · Enter = add · Esc = cancel" }))
                    .child(field(&connections::mask(text), "", true, self.caret)),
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
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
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
                                    .items_center()
                                    .gap_2()
                                    .p_2()
                                    .bg(rgb(PANEL))
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        div()
                                            .id("search")
                                            .flex_1()
                                            .cursor_text()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_focus(Focus::Search);
                                                cx.notify();
                                            }))
                                            .child(field(&self.search, "Search keys…", self.focus == Focus::Search, self.caret)),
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
