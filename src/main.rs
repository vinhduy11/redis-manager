mod commands;
mod connections;
mod key_tree;
mod redis_client;
mod theme;

use commands::Action;
use gpui::{
    div, point, prelude::*, px, rgb, size, AnyElement, App, Application, Bounds, Context, Div,
    FocusHandle, KeyDownEvent, SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use std::collections::{HashMap, HashSet};
use theme::*;

const DELIM: &str = ":";
const MAX_CONSOLE_LINES: usize = 200;

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    Search,
    Console,
    Prompt,
}

#[derive(Clone, Copy, PartialEq)]
enum PromptKind {
    Act(Action),
    NewConnection,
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
    console_out: Vec<String>,
    prompt: Option<(PromptKind, String)>,
    confirm_delete: bool,
    focus: Focus,
}

fn badge(kind: &str) -> impl IntoElement {
    let c = kind_color(kind);
    div()
        .w(px(44.))
        .py(px(1.))
        .rounded_sm()
        .text_size(px(10.))
        .text_center()
        .font_family(MONO)
        .text_color(rgb(c))
        .border_1()
        .border_color(rgb(c))
        .child(kind.to_string())
}

fn btn(id: &'static str, label: &'static str, color: u32) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_md()
        .text_size(px(12.))
        .text_color(rgb(color))
        .border_1()
        .border_color(rgb(if color == FG { BORDER } else { color }))
        .hover(|d| d.bg(rgb(MUTED)))
        .child(label)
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

/// A text field drawn as a box; `▏` marks the caret when focused.
fn field(text: &str, placeholder: &str, focused: bool) -> Div {
    let empty = text.is_empty();
    div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(if focused { ACCENT } else { BORDER }))
        .text_size(px(12.))
        .font_family(MONO)
        .text_color(rgb(if empty && !focused { FG_MUTED } else { FG }))
        .child(if empty && !focused {
            placeholder.to_string()
        } else {
            format!("{text}{}", if focused { "▏" } else { "" })
        })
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
            prompt: None,
            confirm_delete: false,
            focus: Focus::None,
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
                self.keys = keys;
            }
            Err(e) => self.status = format!("scan failed: {e}"),
        }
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
        self.focus = Focus::Prompt;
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
        self.focus = Focus::None;
    }

    fn submit_console(&mut self) {
        let line = std::mem::take(&mut self.console_in);
        if line.trim().is_empty() {
            return;
        }
        self.console_out.push(format!("{}> {line}", connections::label(&self.urls[self.cur])));
        match commands::tokenize(&line) {
            Err(e) => self.console_out.push(format!("(error) {e}")),
            Ok(args) => {
                let out = self.run(&args);
                let total = out.lines().count();
                self.console_out.extend(out.lines().take(MAX_CONSOLE_LINES).map(String::from));
                if total > MAX_CONSOLE_LINES {
                    self.console_out.push(format!("… {} more lines hidden", total - MAX_CONSOLE_LINES));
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
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        match k.key.as_str() {
            "enter" => match self.focus {
                Focus::Search => self.reload_keys(),
                Focus::Console => self.submit_console(),
                Focus::Prompt => self.submit_prompt(),
                Focus::None => {}
            },
            "escape" => {
                self.prompt = None;
                self.confirm_delete = false;
                self.focus = Focus::None;
            }
            key => {
                let paste = key == "v" && (m.platform || m.control);
                let text = if paste {
                    cx.read_from_clipboard().and_then(|c| c.text()).map(|t| t.replace('\n', " "))
                } else if key == "backspace" {
                    None
                } else if m.platform || m.control {
                    return;
                } else {
                    k.key_char.clone()
                };
                let buf = match self.focus {
                    Focus::Search => &mut self.search,
                    Focus::Console => &mut self.console_in,
                    Focus::Prompt => match self.prompt.as_mut() {
                        Some((_, b)) => b,
                        None => return,
                    },
                    Focus::None => return,
                };
                if key == "backspace" {
                    buf.pop();
                } else if let Some(t) = text {
                    buf.push_str(&t);
                }
            }
        }
        cx.notify();
    }

    fn conn_tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let many = self.urls.len() > 1;
        let mut tabs: Vec<AnyElement> = self
            .urls
            .iter()
            .enumerate()
            .map(|(i, url)| {
                let on = i == self.cur;
                let ok = on && self.con.is_some();
                let c = if !on { FG_MUTED } else if ok { ACCENT } else { DANGER };
                div()
                    .id(SharedString::from(format!("conn-{i}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py(px(7.))
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .text_color(rgb(if on { FG } else { FG_MUTED }))
                    .when(on, |d| d.bg(rgb(BG)).border_b_2().border_color(rgb(c)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.cur != i || this.con.is_none() {
                            this.connect(i);
                        }
                        cx.notify();
                    }))
                    .child(div().size(px(8.)).rounded_full().bg(rgb(c)))
                    .child(connections::label(url))
                    .when(many, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("conn-x-{i}")))
                                .text_color(rgb(FG_MUTED))
                                .hover(|d| d.text_color(rgb(DANGER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let gone = this.urls.remove(i);
                                    connections::forget(&gone);
                                    let saved = connections::save(&this.urls);
                                    if i < this.cur {
                                        this.cur -= 1;
                                    } else if i == this.cur {
                                        this.connect(this.cur.min(this.urls.len() - 1));
                                    }
                                    if let Err(e) = saved {
                                        this.status = format!("connection removed, but not saved: {e}");
                                    }
                                    cx.notify();
                                }))
                                .child("✕"),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        tabs.push(
            div()
                .id("conn-add")
                .cursor_pointer()
                .px_3()
                .py(px(7.))
                .text_color(rgb(FG_MUTED))
                .hover(|d| d.text_color(rgb(ACCENT)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prompt = Some((PromptKind::NewConnection, "redis://".into()));
                    this.focus = Focus::Prompt;
                    cx.notify();
                }))
                .child("+")
                .into_any_element(),
        );
        tabs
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
        let tree = key_tree::build(self.keys.iter().map(|k| k.as_str()), DELIM);
        key_tree::flatten(&tree, DELIM, &self.expanded)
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
                    .when(on, |d| d.bg(rgb(MUTED)))
                    .hover(|d| d.bg(rgb(CARD)))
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
        let prompt_bar = self.prompt.as_ref().filter(|(pk, _)| *pk != PromptKind::NewConnection).map(|(pk, text)| {
            let label = match pk {
                PromptKind::NewConnection => "Connection URL".to_string(),
                PromptKind::Act(Action::Rename) => "New name".to_string(),
                PromptKind::Act(Action::Ttl) => "TTL seconds (empty = no expiry)".to_string(),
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
                .child(field(text, "", true).flex_1())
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
                _ => true,
            };
            let prefill = match kind.as_str() {
                "hash" | "zset" => format!("{f} {v}"),
                "string" => v.clone(),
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
                .hover(|d| d.bg(rgb(CARD)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !editable {
                        this.status = "this value cannot be edited here without losing data (too large, binary, spaced field or stream)".into();
                    } else if !matches!(this.prompt, Some((PromptKind::NewConnection, _))) {
                        this.open_prompt(Action::Add, prefill.clone());
                    }
                    cx.notify();
                }))
                .child(div().w(px(180.)).text_color(rgb(FG_MUTED)).child(f.clone()))
                .child(div().flex_1().child(v.clone()))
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

        let console = div()
            .border_t_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CARD))
            .font_family(MONO)
            .text_size(px(12.))
            .child(
                div()
                    .id("console-toggle")
                    .cursor_pointer()
                    .flex()
                    .px_3()
                    .py(px(4.))
                    .text_size(px(11.))
                    .text_color(rgb(FG_MUTED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.console = !this.console;
                        cx.notify();
                    }))
                    .child(div().flex_1().child(if self.console { "▾ Console" } else { "▸ Console" }))
                    .child(format!("{} · {}", self.status, label)),
            )
            .when(self.console, |d| {
                let skip = self.console_out.len().saturating_sub(7);
                d.child(
                    div()
                        .h(px(150.))
                        .px_3()
                        .pb_2()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().overflow_hidden().children(
                            self.console_out.iter().skip(skip).map(|l| {
                                div().text_color(rgb(if l.contains("> ") { ACCENT } else if l.starts_with("(error)") { DANGER } else { FG })).child(l.clone())
                            }),
                        ))
                        .child(
                            div()
                                .id("console-input")
                                .cursor_text()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.focus = Focus::Console;
                                    cx.notify();
                                }))
                                .child(field(&self.console_in, if ok { "Type a command, Enter to run" } else { "(not connected)" }, self.focus == Focus::Console)),
                        ),
                )
            });

        let tree_prompt = match &self.prompt {
            Some((PromptKind::NewConnection, text)) => Some(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(div().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("Connection URL · Enter = add · Esc = cancel"))
                    .child(field(&connections::mask(text), "", true)),
            ),
            _ => None,
        };

        div()
            .id("root")
            .track_focus(&self.fh)
            .on_key_down(cx.listener(|this, ev, _, cx| this.on_key(ev, cx)))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .text_size(px(13.))
            .when(cfg!(target_os = "macos"), |d| d.pt(px(30.)))
            .child(div().flex().bg(rgb(CARD)).border_b_1().border_color(rgb(BORDER)).children(self.conn_tabs(cx)))
            .children(tree_prompt)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(260.))
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(rgb(BORDER))
                            .child(
                                div().p_2().child(
                                    div()
                                        .id("search")
                                        .cursor_text()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.focus = Focus::Search;
                                            cx.notify();
                                        }))
                                        .child(field(&self.search, "Search keys…", self.focus == Focus::Search)),
                                ),
                            )
                            .child(div().id("tree").flex_1().overflow_y_scroll().children(self.tree(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .child(div().flex().bg(rgb(CARD)).border_b_1().border_color(rgb(BORDER)).children(self.tabs(cx)))
                            .child(self.value_view(cx)),
                    )
                    .children(inspector),
            )
            .child(console)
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
