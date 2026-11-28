//! Modal dialogs: cell format, page setup, Mermaid editor, sheet rename, help.

use dioxus::prelude::*;
use mdxl_core::page::{PAPERS, PageSetup, Paper, Scale};
use mdxl_core::{Edge, HAlign, Line, ObjectKind, VAlign};

use crate::state::{App, Dialog};
use crate::toolbar::{FONTS, FORMATS, LINES};

pub fn edit_mermaid(mut app: App, id: Option<u64>) {
    let code = match id {
        Some(id) => {
            let book = app.book.peek();
            let doc = book.doc();
            doc.find_object(id)
                .and_then(|(p, b)| match &doc.parts[p].blocks[b] {
                    mdxl_core::Block::Object(o) => match &o.kind {
                        ObjectKind::Mermaid { code } => Some(code.clone()),
                        _ => None,
                    },
                    _ => None,
                })
                .unwrap_or_default()
        }
        None => "flowchart LR\n  A[申請] --> B{承認?}\n  B -->|はい| C[発注]\n  B -->|いいえ| D[差し戻し]".to_string(),
    };
    app.dialog.set(Dialog::Mermaid { id, code });
}

fn close(mut app: App) {
    app.dialog.set(Dialog::None);
    crate::js::focus_input();
}

#[component]
pub fn Dialogs() -> Element {
    let app = use_context::<App>();
    let dialog = app.dialog.read().clone();
    match dialog {
        Dialog::None => rsx! {},
        Dialog::Format => rsx! { FormatDialog {} },
        Dialog::PageSetup => rsx! { PageSetupDialog {} },
        Dialog::Mermaid { id, code } => rsx! { MermaidDialog { id, code } },
        Dialog::Rename { sheet, name } => rsx! { RenameDialog { sheet, name } },
        Dialog::Help => rsx! { HelpDialog {} },
    }
}

#[component]
fn Modal(title: String, wide: Option<bool>, children: Element) -> Element {
    let app = use_context::<App>();
    let class = if wide.unwrap_or(false) {
        "modal wide"
    } else {
        "modal"
    };
    rsx! {
        div { class: "modal-backdrop", onmousedown: move |_| close(app),
            div {
                class: "{class}", role: "dialog", aria_modal: true, aria_label: "{title}", tabindex: "-1",
                onmounted: move |_| crate::js::run("requestAnimationFrame(() => { const dialog = document.querySelector('.modal'); if (dialog && !dialog.contains(document.activeElement)) (dialog.querySelector('[autofocus]') || dialog).focus(); })"),
                onmousedown: move |e| e.stop_propagation(),
                onkeydown: move |e| {
                    if e.data().key() == Key::Escape {
                        close(app);
                    }
                },
                div { class: "modal-title", "{title}"
                    button { class: "modal-close", aria_label: "閉じる", onclick: move |_| close(app), "✕" }
                }
                {children}
            }
        }
    }
}

#[component]
fn FormatDialog() -> Element {
    let app = use_context::<App>();
    let s = *app.sel.peek();
    let si = app.si();
    let original = app.book.peek().style(si, s.anchor.0, s.anchor.1);
    let mut st = use_signal(|| original.clone());
    let mut tab = use_signal(|| 0u8);
    let mut line = use_signal(|| Line::Thin);
    let mut line_color = use_signal(|| "#000000".to_string());
    let sample = {
        let book = app.book.peek();
        match book.value(si, s.anchor.0, s.anchor.1) {
            mdxl_core::Value::Number(v) => {
                let locale = ironcalc_base_locale();
                locale
                    .map(|l| {
                        ironcalc_base::formatter::format::format_number(v, &st.read().format, l)
                            .text
                    })
                    .unwrap_or_default()
            }
            _ => book.display(si, s.anchor.0, s.anchor.1),
        }
    };
    let apply = move |_| {
        let decls = mdxl_core::style::diff(&original, &st.peek());
        if !decls.is_empty() {
            app.format(decls);
        }
        close(app);
    };
    let cur = st.read().clone();
    let t = *tab.read();
    let tabs = ["表示形式", "配置", "フォント", "罫線", "塗りつぶし"];
    let edge = move || Some(Edge::new(*line.peek(), &line_color.peek()));
    rsx! {
        Modal { title: "セルの書式設定",
            div { class: "tabs",
                for (i, name) in tabs.iter().enumerate() {
                    button { class: if t == i as u8 { "tab on" } else { "tab" }, onclick: move |_| tab.set(i as u8), "{name}" }
                }
            }
            div { class: "modal-body",
                if t == 0 {
                    div { class: "field-grid",
                        label { "分類" }
                        select {
                            onchange: move |e| st.write().format = e.value(),
                            for (code, label) in FORMATS {
                                option { value: "{code}", selected: *code == cur.format, "{label}" }
                            }
                        }
                        label { "書式コード" }
                        input { value: "{cur.format}", oninput: move |e| st.write().format = e.value() }
                        label { "サンプル" }
                        div { class: "sample", "{sample}" }
                    }
                    p { class: "hint", "Excel と同じ書式コードが使えます（例: #,##0;[Red]-#,##0、yyyy\"年\"m\"月\"d\"日\"）。" }
                }
                if t == 1 {
                    div { class: "field-grid",
                        label { "横位置" }
                        select {
                            onchange: move |e| st.write().halign = HAlign::parse(&e.value()).unwrap_or_default(),
                            for (v, label) in [(HAlign::General, "標準"), (HAlign::Left, "左詰め"), (HAlign::Center, "中央揃え"), (HAlign::Right, "右詰め"), (HAlign::Fill, "繰り返し"), (HAlign::Justify, "両端揃え"), (HAlign::CenterAcross, "選択範囲内で中央"), (HAlign::Distributed, "均等割り付け")] {
                                option { value: "{v.name()}", selected: v == cur.halign, "{label}" }
                            }
                        }
                        label { "縦位置" }
                        select {
                            onchange: move |e| st.write().valign = VAlign::parse(&e.value()).unwrap_or_default(),
                            for (v, label) in [(VAlign::Top, "上詰め"), (VAlign::Middle, "中央揃え"), (VAlign::Bottom, "下詰め"), (VAlign::Justify, "両端揃え"), (VAlign::Distributed, "均等割り付け")] {
                                option { value: "{v.name()}", selected: v == cur.valign, "{label}" }
                            }
                        }
                        label { "インデント" }
                        input { r#type: "number", min: "0", max: "15", value: "{cur.indent}", oninput: move |e| st.write().indent = e.value().parse().unwrap_or(0) }
                        label { "角度" }
                        input { r#type: "number", min: "-90", max: "90", value: "{cur.rotate}", oninput: move |e| st.write().rotate = e.value().parse::<i16>().unwrap_or(0).clamp(-90, 90) }
                        label { "" }
                        div { class: "checks",
                            label { input { r#type: "checkbox", checked: cur.wrap, onchange: move |e| st.write().wrap = e.checked() } "折り返して全体を表示" }
                            label { input { r#type: "checkbox", checked: cur.shrink, onchange: move |e| st.write().shrink = e.checked() } "縮小して全体を表示" }
                            label { input { r#type: "checkbox", checked: cur.vertical, onchange: move |e| st.write().vertical = e.checked() } "縦書き" }
                        }
                    }
                }
                if t == 2 {
                    div { class: "field-grid",
                        label { "フォント" }
                        select {
                            onchange: move |e| st.write().font = e.value(),
                            if !FONTS.iter().any(|(f, _)| *f == cur.font) {
                                option { value: "{cur.font}", selected: true, "{cur.font}" }
                            }
                            for (f, label) in FONTS {
                                option { value: "{f}", selected: *f == cur.font, "{label}" }
                            }
                        }
                        label { "サイズ (pt)" }
                        input { r#type: "number", step: "0.5", min: "1", max: "409", value: "{cur.size}", oninput: move |e| if let Ok(v) = e.value().parse::<f64>() { st.write().size = v.clamp(1.0, 409.0) } }
                        label { "下線" }
                        select {
                            onchange: move |e| st.write().underline = e.value().parse().unwrap_or(0),
                            option { value: "0", selected: cur.underline == 0, "なし" }
                            option { value: "1", selected: cur.underline == 1, "一重" }
                            option { value: "2", selected: cur.underline == 2, "二重" }
                        }
                        label { "色" }
                        input { r#type: "color", value: "{cur.color.clone().unwrap_or(\"#000000\".into())}", onchange: move |e| st.write().color = Some(e.value().to_uppercase()) }
                        label { "" }
                        div { class: "checks",
                            label { input { r#type: "checkbox", checked: cur.bold, onchange: move |e| st.write().bold = e.checked() } "太字" }
                            label { input { r#type: "checkbox", checked: cur.italic, onchange: move |e| st.write().italic = e.checked() } "斜体" }
                            label { input { r#type: "checkbox", checked: cur.strike, onchange: move |e| st.write().strike = e.checked() } "取り消し線" }
                        }
                    }
                }
                if t == 3 {
                    div { class: "field-grid",
                        label { "線のスタイル" }
                        select {
                            onchange: move |e| if let Some(l) = Line::parse(&e.value()) { line.set(l) },
                            for (l, label) in LINES {
                                option { value: "{l.name()}", selected: *l == *line.read(), "{label}" }
                            }
                        }
                        label { "色" }
                        input { r#type: "color", value: "{line_color}", onchange: move |e| line_color.set(e.value().to_uppercase()) }
                    }
                    div { class: "border-buttons",
                        button { onclick: move |_| { let e = edge(); let mut w = st.write(); w.top = e.clone(); w.right = e.clone(); w.bottom = e.clone(); w.left = e; }, "外枠" }
                        button { onclick: move |_| st.write().top = edge(), "上" }
                        button { onclick: move |_| st.write().bottom = edge(), "下" }
                        button { onclick: move |_| st.write().left = edge(), "左" }
                        button { onclick: move |_| st.write().right = edge(), "右" }
                        button { onclick: move |_| st.write().diag_down = edge(), "＼" }
                        button { onclick: move |_| st.write().diag_up = edge(), "／" }
                        button { onclick: move |_| { let mut w = st.write(); w.top = None; w.right = None; w.bottom = None; w.left = None; w.diag_up = None; w.diag_down = None; }, "なし" }
                    }
                    BorderPreview { style: cur.clone() }
                    p { class: "hint", "複数セルの外枠・格子はツールバーの罫線メニューが便利です。" }
                }
                if t == 4 {
                    div { class: "field-grid",
                        label { "背景色" }
                        input { r#type: "color", value: "{cur.fill.clone().unwrap_or(\"#FFFFFF\".into())}", onchange: move |e| st.write().fill = Some(e.value().to_uppercase()) }
                        label { "" }
                        button { onclick: move |_| st.write().fill = None, "塗りつぶしなし" }
                    }
                }
            }
            div { class: "modal-actions",
                button { onclick: move |_| close(app), "キャンセル" }
                button { class: "primary", onclick: apply, "OK" }
            }
        }
    }
}

fn ironcalc_base_locale() -> Option<&'static ironcalc_base::locale::Locale> {
    ironcalc_base::locale::get_locale("en").ok()
}

#[component]
fn BorderPreview(style: mdxl_core::CellStyle) -> Element {
    let css = |e: &Option<Edge>| {
        e.as_ref()
            .map(mdxl_core::html::edge_css)
            .unwrap_or_else(|| "1px dotted #ddd".into())
    };
    let fill = style.fill.clone().unwrap_or_else(|| "#fff".into());
    rsx! {
        div { class: "border-preview",
            style: "border-top:{css(&style.top)};border-right:{css(&style.right)};border-bottom:{css(&style.bottom)};border-left:{css(&style.left)};background:{fill}",
            "文字列"
        }
    }
}

#[component]
fn PageSetupDialog() -> Element {
    let app = use_context::<App>();
    let si = app.si();
    let sheet_name = app.book.peek().sheet_name(si);
    let mut scope_sheet = use_signal(|| false);
    let initial = move |sheet: bool| -> PageSetup {
        let book = app.book.peek();
        let base = book.doc().page.clone();
        if sheet {
            book.meta(si).map(|m| m.page.over(&base)).unwrap_or(base)
        } else {
            base
        }
    };
    let mut page = use_signal(|| initial(false));
    let print_area = app
        .book
        .peek()
        .meta(si)
        .and_then(|m| m.print_area)
        .map(|r| r.to_string())
        .unwrap_or_default();
    let mut area = use_signal(|| print_area.clone());
    let p = page.read().clone();
    let paper = p.paper.clone().unwrap_or_else(Paper::a4).name;
    let landscape = p.landscape.unwrap_or(false);
    let m = p.margin_mm();
    let scale_kind = match p.scale {
        None | Some(Scale::Percent(_)) => "percent",
        Some(Scale::Fit { wide: 1, tall: 0 }) => "fit-width",
        Some(Scale::Fit { .. }) => "fit-page",
    };
    let percent = match p.scale {
        Some(Scale::Percent(v)) => v,
        _ => 100.0,
    };
    let mut set_margin = move |i: usize, v: String| {
        if let Ok(v) = v.parse::<f64>() {
            let mut w = page.write();
            let mut m = w.margin_mm();
            m[i] = v.max(0.0);
            w.margin = Some(m);
        }
    };
    let apply = move |_| {
        let new = page.peek().clone();
        let area_text = area.peek().trim().to_string();
        let sheet = *scope_sheet.peek();
        app.change(|b| {
            b.transact(|b| {
                if sheet {
                    let base = b.doc().page.clone();
                    b.edit_sheet_meta(si, |meta| meta.page = diff_page(&new, &base))?;
                } else {
                    b.edit_page(|pg| *pg = new.clone())?;
                }
                let parsed = mdxl_core::refs::parse_range(&area_text);
                b.edit_sheet_meta(si, |meta| meta.print_area = parsed)
            })
        });
        close(app);
    };
    rsx! {
        Modal { title: "ページ設定",
            div { class: "modal-body",
                div { class: "field-grid",
                    label { "適用先" }
                    div { class: "checks",
                        label { input { r#type: "radio", name: "scope", checked: !*scope_sheet.read(), onchange: move |_| { scope_sheet.set(false); page.set(initial(false)); } } "文書全体" }
                        label { input { r#type: "radio", name: "scope", checked: *scope_sheet.read(), onchange: move |_| { scope_sheet.set(true); page.set(initial(true)); } } "このシート（{sheet_name}）だけ" }
                    }
                    label { "用紙" }
                    select {
                        onchange: move |e| page.write().paper = Paper::by_name(&e.value()),
                        for (name, w, h, _) in PAPERS {
                            option { value: "{name}", selected: *name == paper, "{name} ({w}×{h} mm)" }
                        }
                    }
                    label { "向き" }
                    div { class: "checks",
                        label { input { r#type: "radio", name: "orient", checked: !landscape, onchange: move |_| page.write().landscape = Some(false) } "縦" }
                        label { input { r#type: "radio", name: "orient", checked: landscape, onchange: move |_| page.write().landscape = Some(true) } "横" }
                    }
                    label { "拡大縮小" }
                    div { class: "checks",
                        label { input { r#type: "radio", name: "scale", checked: scale_kind == "percent", onchange: move |_| page.write().scale = Some(Scale::Percent(100.0)) } "倍率" }
                        input { r#type: "number", class: "short", min: "10", max: "400", value: "{percent}", disabled: scale_kind != "percent", oninput: move |e| if let Ok(v) = e.value().parse::<f64>() { page.write().scale = Some(Scale::Percent(v.clamp(10.0, 400.0))) } }
                        "%"
                        label { input { r#type: "radio", name: "scale", checked: scale_kind == "fit-width", onchange: move |_| page.write().scale = Some(Scale::Fit { wide: 1, tall: 0 }) } "横 1 ページに収める" }
                        label { input { r#type: "radio", name: "scale", checked: scale_kind == "fit-page", onchange: move |_| page.write().scale = Some(Scale::Fit { wide: 1, tall: 1 }) } "1 ページに収める" }
                    }
                    label { "余白 (mm)" }
                    div { class: "margins",
                        label { "上" input { r#type: "number", value: "{m[0]}", oninput: move |e| set_margin(0, e.value()) } }
                        label { "右" input { r#type: "number", value: "{m[1]}", oninput: move |e| set_margin(1, e.value()) } }
                        label { "下" input { r#type: "number", value: "{m[2]}", oninput: move |e| set_margin(2, e.value()) } }
                        label { "左" input { r#type: "number", value: "{m[3]}", oninput: move |e| set_margin(3, e.value()) } }
                    }
                    label { "ページ中央" }
                    div { class: "checks",
                        label { input { r#type: "checkbox", checked: p.center_h.unwrap_or(false), onchange: move |e| page.write().center_h = Some(e.checked()) } "水平" }
                        label { input { r#type: "checkbox", checked: p.center_v.unwrap_or(false), onchange: move |e| page.write().center_v = Some(e.checked()) } "垂直" }
                    }
                    label { "ヘッダー" }
                    input { value: "{p.header.clone().unwrap_or_default()}", placeholder: "&L左&C中央&R右", oninput: move |e| { let v = e.value(); page.write().header = (!v.is_empty()).then_some(v); } }
                    label { "フッター" }
                    input { value: "{p.footer.clone().unwrap_or_default()}", placeholder: "&C&P / &N", oninput: move |e| { let v = e.value(); page.write().footer = (!v.is_empty()).then_some(v); } }
                    label { "印刷範囲" }
                    input { value: "{area}", placeholder: "A1:H40（空欄で全体）", oninput: move |e| area.set(e.value()) }
                }
                p { class: "hint", "ヘッダー・フッターは Excel と同じ記号: &P ページ番号、&N 総ページ数、&D 日付、&T 時刻、&A シート名、&F ファイル名。" }
            }
            div { class: "modal-actions",
                button { onclick: move |_| close(app), "キャンセル" }
                button { class: "primary", onclick: apply, "OK" }
            }
        }
    }
}

/// Keeps only the settings that differ from the document's, so a sheet
/// override stays minimal.
fn diff_page(sheet: &PageSetup, base: &PageSetup) -> PageSetup {
    fn keep<T: PartialEq + Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
        if a == b { None } else { a.clone() }
    }
    PageSetup {
        paper: keep(&sheet.paper, &base.paper),
        landscape: keep(&sheet.landscape, &base.landscape),
        margin: keep(&sheet.margin, &base.margin),
        header_margin: keep(&sheet.header_margin, &base.header_margin),
        footer_margin: keep(&sheet.footer_margin, &base.footer_margin),
        header: keep(&sheet.header, &base.header),
        footer: keep(&sheet.footer, &base.footer),
        scale: keep(&sheet.scale, &base.scale),
        center_h: keep(&sheet.center_h, &base.center_h),
        center_v: keep(&sheet.center_v, &base.center_v),
        print_gridlines: keep(&sheet.print_gridlines, &base.print_gridlines),
        print_headings: keep(&sheet.print_headings, &base.print_headings),
    }
}

const TEMPLATES: &[(&str, &str)] = &[
    (
        "フローチャート",
        "flowchart TD\n  A[開始] --> B{条件}\n  B -->|はい| C[処理]\n  B -->|いいえ| D[終了]",
    ),
    (
        "シーケンス",
        "sequenceDiagram\n  利用者->>システム: 申請\n  システム-->>承認者: 通知\n  承認者->>システム: 承認",
    ),
    (
        "円グラフ",
        "pie title 構成\n  \"A\" : 40\n  \"B\" : 35\n  \"C\" : 25",
    ),
    (
        "棒グラフ",
        "xychart-beta\n  title \"売上\"\n  x-axis [1月, 2月, 3月]\n  bar [120, 180, 150]",
    ),
    (
        "ガント",
        "gantt\n  dateFormat YYYY-MM-DD\n  section 準備\n  設計 :a1, 2026-01-05, 7d\n  実装 :after a1, 10d",
    ),
    (
        "マインドマップ",
        "mindmap\n  root((計画))\n    目的\n    体制\n    日程",
    ),
];

#[component]
fn MermaidDialog(id: Option<u64>, code: String) -> Element {
    let app = use_context::<App>();
    let mut text = use_signal(|| code.clone());
    let si = app.si();
    let preview = match mdxl_core::mermaid::render(&app.book.read(), Some(si), &text.read()) {
        Ok(svg) => svg,
        Err(e) => format!(
            "<div class=\"obj-error\">{}</div>",
            mdxl_core::html::escape(&e)
        ),
    };
    let save = move |_| {
        let code = text.peek().trim_end().to_string();
        let at = app.sel.peek().anchor;
        match id {
            Some(id) => {
                app.change(|b| b.set_mermaid(id, &code));
            }
            None => {
                app.change(|b| {
                    b.add_object(
                        si,
                        ObjectKind::Mermaid { code: code.clone() },
                        (at.0, at.1 + 1),
                        None,
                    )
                    .map(|_| ())
                });
            }
        }
        close(app);
    };
    rsx! {
        Modal { title: "図形・グラフ (Mermaid)", wide: true,
            div { class: "modal-body mermaid-edit",
                div { class: "mermaid-src",
                    div { class: "templates",
                        for (label, tpl) in TEMPLATES {
                            button { onclick: move |_| text.set(tpl.to_string()), "{label}" }
                        }
                    }
                    textarea { value: "{text}", spellcheck: "false", oninput: move |e| text.set(e.value()) }
                    p { class: "hint", "{{B2:B5}} でセル範囲の値、{{pie A2:A5 B2:B5}} で円グラフの行を挿入できます（データに追従します）。" }
                }
                div { class: "mermaid-preview", dangerous_inner_html: "{preview}" }
            }
            div { class: "modal-actions",
                if let Some(id) = id {
                    button {
                        class: "danger",
                        onclick: move |_| {
                            app.change(|b| b.delete_object(id));
                            close(app);
                        },
                        "削除"
                    }
                }
                div { class: "spacer-flex" }
                button { onclick: move |_| close(app), "キャンセル" }
                button { class: "primary", onclick: save, "OK" }
            }
        }
    }
}

#[component]
fn RenameDialog(sheet: u32, name: String) -> Element {
    let app = use_context::<App>();
    let mut text = use_signal(|| name.clone());
    let apply = move || {
        let n = text.peek().clone();
        app.change(|b| b.rename_sheet(sheet, &n));
        close(app);
    };
    rsx! {
        Modal { title: "シート名の変更",
            div { class: "modal-body",
                input {
                    class: "full",
                    value: "{text}",
                    autofocus: true,
                    oninput: move |e| text.set(e.value()),
                    onkeydown: move |e| if e.data().key() == Key::Enter { apply() },
                    onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                }
                p { class: "hint", "シート名は表の直前の見出しとして Markdown に保存されます。" }
            }
            div { class: "modal-actions",
                button { onclick: move |_| close(app), "キャンセル" }
                button { class: "primary", onclick: move |_| apply(), "OK" }
            }
        }
    }
}

const SHORTCUTS: &[(&str, &str)] = &[
    ("矢印 / Shift+矢印", "移動 / 範囲選択"),
    ("Ctrl+矢印", "データの端へ移動"),
    ("Enter / Tab", "確定して下 / 右へ"),
    ("F2", "セルを編集（もう一度で編集/入力モード切替）"),
    ("Alt+Enter", "セル内改行"),
    ("Ctrl+Enter", "選択範囲に同じ内容を入力"),
    ("F4", "参照の切替 ($A$1 → A$1 → $A1 → A1)"),
    ("Esc", "入力の取り消し"),
    ("Delete / Backspace", "内容を消去 / 消去して入力"),
    ("Ctrl+C / X / V", "コピー / 切り取り / 貼り付け"),
    ("Ctrl+Z / Y", "元に戻す / やり直し"),
    ("Ctrl+B / I / U / 5", "太字 / 斜体 / 下線 / 取り消し線"),
    ("Ctrl+1", "セルの書式設定"),
    ("Ctrl+D / R", "下方向 / 右方向へコピー"),
    ("Ctrl+; / Ctrl+:", "今日の日付 / 現在の時刻"),
    ("Alt+=", "オート SUM"),
    ("Ctrl++ / Ctrl+-", "挿入 / 削除"),
    ("Ctrl+Space / Shift+Space", "列全体 / 行全体を選択"),
    ("Ctrl+A", "すべて選択"),
    ("Ctrl+Shift+$ % # @ !", "通貨 / % / 日付 / 時刻 / 桁区切り"),
    ("Ctrl+Shift+& / _", "外枠 / 罫線を削除"),
    ("Ctrl+9 / Ctrl+0", "行 / 列を非表示（Shift で再表示）"),
    ("Ctrl+PageUp / PageDown", "前 / 次のシート"),
    ("Shift+F11", "シートを追加"),
    ("Ctrl+S / O / P", "保存 / 開く / 印刷"),
];

#[component]
fn HelpDialog() -> Element {
    rsx! {
        Modal { title: "キーボードショートカット",
            div { class: "modal-body help",
                table {
                    for (k, v) in SHORTCUTS {
                        tr { td { kbd { "{k}" } } td { "{v}" } }
                    }
                }
                p { class: "hint", "Mac では Ctrl の代わりに ⌘ も使えます。ファイルはすべて Markdown で保存されます（形式は docs/FORMAT.md）。" }
            }
        }
    }
}
