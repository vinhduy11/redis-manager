mod redis_client;
mod key_tree;
mod theme;

use gpui::{
    div, prelude::*, px, rgb, size, AnyElement, App, Application, Bounds, Context, SharedString,
    Window, WindowBounds, WindowOptions,
};
use std::collections::{HashMap, HashSet};
use theme::*;

const DELIM: &str = ":";

struct Root {
    url: String,
    con: Option<redis::Connection>,
    status: String,
    keys: Vec<String>,
    kinds: HashMap<String, String>,
    details: HashMap<String, redis_client::KeyInfo>,
    open: Vec<String>,
    active: Option<String>,
    expanded: HashSet<String>,
    console: bool,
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

fn btn(id: &'static str, label: &'static str, color: u32) -> impl IntoElement {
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

impl Root {
    fn new() -> Self {
        let url = redis_client::url();
        let mut r = Root {
            url: url.clone(),
            con: None,
            status: String::new(),
            keys: vec![],
            kinds: HashMap::new(),
            details: HashMap::new(),
            open: vec![],
            active: None,
            expanded: HashSet::new(),
            console: true,
        };
        // ponytail: blocking connect/scan on the UI thread; move to a background task if it feels slow.
        match redis_client::connect(&url).and_then(|mut c| {
            let keys = redis_client::scan(&mut c, "*")?;
            let kinds = redis_client::kinds(&mut c, &keys)?;
            Ok((c, keys, kinds))
        }) {
            Ok((c, keys, kinds)) => {
                r.status = format!("{} keys", keys.len());
                r.kinds = keys.iter().cloned().zip(kinds).collect();
                r.keys = keys;
                r.con = Some(c);
            }
            Err(e) => r.status = format!("connection failed: {e}"),
        }
        r
    }

    fn select(&mut self, key: &str) {
        if let Some(c) = self.con.as_mut() {
            match redis_client::key_info(c, key) {
                Ok(i) => {
                    self.details.insert(key.to_string(), i);
                }
                Err(e) => self.status = format!("{key}: {e}"),
            }
        }
        if !self.open.iter().any(|k| k == key) {
            self.open.push(key.to_string());
        }
        self.active = Some(key.to_string());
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
                        this.active = Some(n1.clone());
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
                                this.open.retain(|k| *k != n2);
                                if this.active.as_deref() == Some(n2.as_str()) {
                                    this.active = this.open.last().cloned();
                                }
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
                        if r.folder {
                            if !this.expanded.remove(&path) {
                                this.expanded.insert(path.clone());
                            }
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
}

impl Render for Root {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // connection tabs
        let ok = self.con.is_some();
        let label = self.url.trim_start_matches("redis://").to_string();
        let conns = [div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py(px(7.))
            .bg(rgb(BG))
            .border_b_2()
            .border_color(rgb(if ok { ACCENT } else { DANGER }))
            .child(div().size(px(8.)).rounded_full().bg(rgb(if ok { ACCENT } else { DANGER })))
            .child(label.clone())];

        let detail = self.active.as_ref().and_then(|k| self.details.get(k).map(|d| (k.clone(), d)));
        let value: AnyElement = match &detail {
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(FG_MUTED))
                .child("Select a key")
                .into_any_element(),
            Some((name, k)) => {
                let name = name.clone();
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(badge(&k.kind))
                            .child(div().flex_1().font_family(MONO).text_size(px(14.)).child(name))
                            .child(btn("rename", "Rename", FG))
                            .child(btn("add", "Add field", ACCENT))
                            .child(btn("delete", "Delete", DANGER)),
                    )
                    .child(
                        div().id("rows").flex_1().overflow_y_scroll().children(k.rows.iter().map(|(f, v)| {
                            div()
                                .flex()
                                .px_3()
                                .py(px(6.))
                                .border_b_1()
                                .border_color(rgb(BORDER))
                                .text_size(px(12.))
                                .font_family(MONO)
                                .child(div().w(px(180.)).text_color(rgb(FG_MUTED)).child(f.clone()))
                                .child(div().flex_1().child(v.clone()))
                        })),
                    )
                    .into_any_element()
            }
        };

        let inspector = detail.as_ref().map(|(_, k)| {
            div()
                .w(px(180.))
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(rgb(BORDER))
                .child(div().px_3().py_2().text_size(px(11.)).text_color(rgb(FG_MUTED)).child("INSPECTOR"))
                .child(meta("Type", k.kind.clone()))
                .child(meta("TTL", k.ttl.map_or("no expiry".into(), |t| format!("{t}s"))))
                .child(meta("Items", k.rows.len().to_string()))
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
                d.child(
                    div()
                        .h(px(110.))
                        .px_3()
                        .pb_2()
                        .child(div().text_color(rgb(ACCENT)).child(format!("{label}> PING")))
                        .child(if ok { "PONG" } else { "(not connected)" }),
                )
            });

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .text_size(px(13.))
            .child(div().flex().bg(rgb(CARD)).border_b_1().border_color(rgb(BORDER)).children(conns))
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
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(rgb(CARD))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .text_size(px(12.))
                                        .text_color(rgb(FG_MUTED))
                                        .child("Search keys (pattern)…"),
                                ),
                            )
                            .child(div().id("tree").flex_1().overflow_y_scroll().children(self.tree(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().flex().bg(rgb(CARD)).border_b_1().border_color(rgb(BORDER)).children(self.tabs(cx)))
                            .child(value),
                    )
                    .children(inspector),
            )
            .child(console)
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| Root::new())
            },
        )
        .unwrap();
        cx.activate(true);
    });
}
