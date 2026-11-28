//! mdxl: an Excel-like spreadsheet whose files are Markdown.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod dialogs;
mod editor;
mod files;
mod grid;
mod js;
mod state;
mod toolbar;

use dioxus::html::HasFileData;
use dioxus::prelude::*;
use mdxl_core::html::{HtmlOptions, document_html};

use state::{App, Dialog, Menu, MenuKind, View};

const CSS: &str = include_str!("../assets/app.css");
const AUTOSAVE_KEY: &str = "mdxl-autosave";

fn main() {
    #[cfg(feature = "desktop")]
    {
        use dioxus::desktop::{Config, WindowBuilder};
        let window = WindowBuilder::new()
            .with_title("mdxl")
            .with_inner_size(dioxus::desktop::LogicalSize::new(1280.0, 820.0));
        // Let Windows fit the first workbook to the monitor's work area, above the taskbar.
        #[cfg(target_os = "windows")]
        let window = window.with_maximized(true);
        dioxus::LaunchBuilder::desktop()
            .with_cfg(Config::new().with_window(window).with_menu(None))
            .launch(Root);
    }
    #[cfg(not(feature = "desktop"))]
    dioxus::launch(Root);
}

#[component]
fn Root() -> Element {
    let app = use_context_provider(App::new);
    use_context_provider(|| grid::GeomCache(Default::default()));

    // Browser glue: clipboard paste, shortcuts outside the grid, restore.
    use_future(move || async move {
        let mut channel = document::eval(js::BOOT);
        restore_autosave(app).await;
        js::focus_input();
        loop {
            let Ok(msg) = channel.recv::<serde_json::Value>().await else {
                break;
            };
            match msg.get("t").and_then(|v| v.as_str()) {
                Some("paste") => {
                    let text = msg
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if *app.view.peek() == View::Grid && app.editing.peek().is_none() {
                        app.paste(text);
                    }
                }
                Some("cmd") => match msg.get("name").and_then(|v| v.as_str()) {
                    Some("s") => files::save(app, false),
                    Some("o") => files::open(),
                    Some("p") => files::print(app),
                    _ => {}
                },
                _ => {}
            }
        }
    });

    // Keep an autosaved copy in the browser and warn before leaving with changes.
    use_effect(move || {
        let _rev = app.rev.read();
        let dirty = *app.dirty.read();
        js::set_dirty(dirty);
        if cfg!(target_arch = "wasm32") && dirty {
            let book = app.book.peek();
            if book.doc().parts.len() == 1 && book.assets.is_empty() {
                let payload =
                    serde_json::json!({ "name": app.file.peek().name, "md": book.to_markdown() });
                js::run(&format!(
                    "try {{ localStorage.setItem('{AUTOSAVE_KEY}', {}) }} catch (e) {{}}",
                    serde_json::to_string(&payload.to_string()).unwrap_or_default()
                ));
            }
        }
    });

    let view = *app.view.read();
    let menu = app.menu.read().clone();
    rsx! {
        style { {CSS} }
        div {
            class: "app",
            ondragover: move |e| e.prevent_default(),
            ondrop: move |e| {
                e.prevent_default();
                let files = e.data().files();
                if !files.is_empty() {
                    files::open_files(app, files);
                }
            },
            onclick: move |_| {
                if app.menu.peek().is_some() {
                    let mut m = app.menu;
                    m.set(None);
                }
            },
            Header {}
            toolbar::Toolbar {}
            if view == View::Grid {
                editor::FormulaBar {}
            }
            div { class: "main",
                match view {
                    View::Grid => rsx! { grid::Grid {} },
                    View::Markdown => rsx! { MarkdownView {} },
                    View::Preview => rsx! { PreviewView {} },
                }
            }
            if view == View::Grid {
                SheetTabs {}
            }
            StatusBar {}
            dialogs::Dialogs {}
            if let Some(Menu { x, y, kind }) = menu {
                match kind {
                    MenuKind::Cell => rsx! { toolbar::CellMenu { x, y } },
                    MenuKind::Tab(si) => rsx! { TabMenu { x, y, si } },
                }
            }
            input {
                id: "mdxl-file",
                r#type: "file",
                multiple: true,
                accept: ".md,.markdown,.txt,.xlsx,.xlsm,.pdf,image/*",
                style: "display:none",
                onchange: move |e| files::open_files(app, e.files()),
            }
            input {
                id: "mdxl-image",
                r#type: "file",
                multiple: true,
                accept: "image/*",
                style: "display:none",
                onchange: move |e| files::insert_images(app, e.files()),
            }
        }
    }
}

async fn restore_autosave(mut app: App) {
    if !cfg!(target_arch = "wasm32") {
        return;
    }
    let read = document::eval(&format!(
        "return localStorage.getItem('{AUTOSAVE_KEY}') || ''"
    ));
    let Ok(raw) = read.join::<String>().await else {
        return;
    };
    if raw.is_empty() {
        return;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let md = v.get("md").and_then(|x| x.as_str()).unwrap_or_default();
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or("無題.md")
        .to_string();
    if md.is_empty() || md == app.book.peek().to_markdown() {
        return;
    }
    if let Ok(book) = mdxl_core::Book::from_markdown(md) {
        app.load(book, state::FileInfo { name, path: None });
        app.dirty.set(true);
        app.status
            .set("前回の編集内容を復元しました（ブラウザ内に自動保存されています）".into());
    }
}

#[component]
fn Header() -> Element {
    let app = use_context::<App>();
    let file = app.file.read().clone();
    let dirty = *app.dirty.read();
    let title = app.book.read().doc().title.clone();
    rsx! {
        div { class: "header",
            div { class: "logo", "mdxl" }
            div { class: "file-name",
                "{file.name}"
                if dirty { span { class: "dirty", title: "未保存の変更があります", " ●" } }
            }
            if let Some(t) = title {
                div { class: "doc-title", "{t}" }
            }
        }
    }
}

#[component]
fn SheetTabs() -> Element {
    let mut app = use_context::<App>();
    let _rev = app.rev.read();
    let current = *app.sheet.read();
    let names: Vec<(u32, String, bool)> = {
        let book = app.book.read();
        (0..book.sheet_count())
            .map(|i| (i, book.sheet_name(i), book.is_sheet_hidden(i)))
            .collect()
    };
    rsx! {
        div { class: "tabs-bar", role: "tablist", aria_label: "シート",
            for (i, name, hidden) in names {
                if !hidden || i == current {
                    button {
                        key: "{i}", role: "tab", aria_selected: i == current,
                        tabindex: if i == current { "0" } else { "-1" },
                        onkeydown: move |e| {
                            let key = e.data().key();
                            if matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End) {
                                e.prevent_default();
                                let book = app.book.peek();
                                let visible: Vec<_> = (0..book.sheet_count()).filter(|n| !book.is_sheet_hidden(*n) || *n == i).collect();
                                drop(book);
                                let pos = visible.iter().position(|n| *n == i).unwrap_or(0);
                                let next = match key { Key::Home => 0, Key::End => visible.len()-1, Key::ArrowLeft => (pos+visible.len()-1)%visible.len(), _ => (pos+1)%visible.len() };
                                app.switch_sheet(visible[next]);
                                crate::js::run("requestAnimationFrame(() => document.querySelector('.sheet-tab.on')?.focus())");
                            }
                        },
                        class: if i == current { "sheet-tab on" } else { "sheet-tab" },
                        onclick: move |_| app.switch_sheet(i),
                        ondoubleclick: move |_| {
                            let name = app.book.peek().sheet_name(i);
                            app.dialog.set(Dialog::Rename { sheet: i, name });
                        },
                        oncontextmenu: move |e| {
                            e.prevent_default();
                            e.stop_propagation();
                            let p = e.data().client_coordinates();
                            app.menu.set(Some(Menu { x: p.x, y: p.y - 120.0, kind: MenuKind::Tab(i) }));
                        },
                        "{name}"
                    }
                }
            }
            button {
                class: "sheet-add",
                title: "シートを追加 (Shift+F11)",
                onclick: move |_| {
                    let mut new = None;
                    app.change(|b| {
                        new = Some(b.add_sheet()?);
                        Ok(())
                    });
                    if let Some(si) = new {
                        app.switch_sheet(si);
                    }
                },
                "+"
            }
        }
    }
}

#[component]
fn TabMenu(x: f64, y: f64, si: u32) -> Element {
    let mut app = use_context::<App>();
    rsx! {
        div { class: "menu context", onmounted: move |_| crate::js::place_menu(), style: "left:{x}px;top:{y}px", onmousedown: move |e| e.stop_propagation(),
            button {
                onclick: move |_| {
                    let name = app.book.peek().sheet_name(si);
                    app.dialog.set(Dialog::Rename { sheet: si, name });
                    app.menu.set(None);
                },
                "名前の変更"
            }
            button {
                onclick: move |_| {
                    app.menu.set(None);
                    if app.change(|b| b.delete_sheet(si)) {
                        let n = app.book.peek().sheet_count();
                        app.switch_sheet(si.min(n.saturating_sub(1)));
                    }
                },
                "削除"
            }
        }
    }
}

#[component]
fn StatusBar() -> Element {
    let mut app = use_context::<App>();
    let _rev = app.rev.read();
    let status = app.status.read().clone();
    let s = *app.sel.read();
    let zoom = *app.zoom.read();
    let view = *app.view.read();
    let stats = if view == View::Grid {
        app.book.read().range_stats(app.si(), s.rect())
    } else {
        None
    };
    let editing = app.editing.read().is_some();
    let mode = if editing { "入力" } else { "準備完了" };
    rsx! {
        div { class: "status-bar",
            span { class: "mode", "{mode}" }
            span { class: "message", "{status}" }
            div { class: "spacer-flex" }
            if let Some((sum, avg, numbers, filled)) = stats {
                span { class: "stat", "平均: {fmt_num(avg)}" }
                span { class: "stat", "データの個数: {filled}" }
                if numbers > 0 {
                    span { class: "stat", "合計: {fmt_num(sum)}" }
                }
            }
            if view == View::Grid {
                select {
                    class: "zoom",
                    title: "拡大率",
                    onchange: move |e| {
                        let z: f64 = e.value().parse().unwrap_or(100.0);
                        app.zoom.set(z / 100.0);
                    },
                    for z in [50, 75, 90, 100, 110, 125, 150, 200] {
                        option { value: "{z}", selected: (zoom * 100.0).round() as i32 == z, "{z}%" }
                    }
                }
            }
        }
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        let s = format!("{}", v as i64);
        let (sign, digits) = s.strip_prefix('-').map(|d| ("-", d)).unwrap_or(("", &s));
        let mut out = String::new();
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        format!("{sign}{out}")
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Markdown source on the left, live rendering on the right.
#[component]
fn MarkdownView() -> Element {
    let mut app = use_context::<App>();
    let text = app.md_text.read().clone();
    let preview = use_memo(move || {
        let text = app.md_text.read().clone();
        match mdxl_core::Book::from_markdown(&text) {
            Ok(mut book) => {
                book.assets = app.book.peek().assets.clone();
                document_html(
                    &book,
                    &HtmlOptions {
                        embed_images: true,
                        gridlines: false,
                        standalone: false,
                    },
                )
            }
            Err(e) => format!(
                "<pre class=\"obj-error\">{}</pre>",
                mdxl_core::html::escape(&e)
            ),
        }
    });
    rsx! {
        div { class: "md-view",
            div { class: "md-pane",
                div { class: "pane-title",
                    "Markdown"
                    button { class: "small", onclick: move |_| app.apply_markdown(), "表に反映" }
                }
                textarea {
                    class: "md-source",
                    value: "{text}",
                    spellcheck: "false",
                    oninput: move |e| app.md_text.set(e.value()),
                    onkeydown: move |e| {
                        let m = e.data().modifiers();
                        if (m.ctrl() || m.meta()) && e.data().key() == Key::Character("s".into()) {
                            e.prevent_default();
                            files::save(app, false);
                        }
                    },
                }
            }
            div { class: "md-pane",
                div { class: "pane-title", "プレビュー" }
                div { class: "md-preview", dangerous_inner_html: "{preview}" }
            }
        }
    }
}

#[component]
fn PreviewView() -> Element {
    let app = use_context::<App>();
    let _rev = app.rev.read();
    let book = app.book.read();
    let page = book.doc().page.clone();
    let html = document_html(
        &book,
        &HtmlOptions {
            embed_images: true,
            gridlines: false,
            standalone: false,
        },
    );
    drop(book);
    let (w, _) = page.paper_mm();
    let m = page.margin_mm();
    rsx! {
        div { class: "preview-view",
            div { class: "paper", style: "width:{w}mm;padding:{m[0]}mm {m[1]}mm {m[2]}mm {m[3]}mm",
                div { dangerous_inner_html: "{html}" }
            }
        }
    }
}
