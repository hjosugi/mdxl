//! The ribbon: file menu, formatting, borders, insert, view.

use dioxus::prelude::*;
use mdxl_core::edit::{Borders, Clear};
use mdxl_core::refs::Rect;
use mdxl_core::{Decl, Edge, HAlign, Line, ObjectKind, VAlign};

use crate::files::Export;
use crate::state::{App, Dialog, View};

pub const FONTS: &[(&str, &str)] = &[
    ("Yu Gothic", "游ゴシック"),
    ("Meiryo", "メイリオ"),
    ("Meiryo UI", "Meiryo UI"),
    ("MS PGothic", "ＭＳ Ｐゴシック"),
    ("MS Gothic", "ＭＳ ゴシック"),
    ("Yu Mincho", "游明朝"),
    ("MS Mincho", "ＭＳ 明朝"),
    ("MS PMincho", "ＭＳ Ｐ明朝"),
    ("BIZ UDPGothic", "BIZ UDPゴシック"),
    ("Noto Sans JP", "Noto Sans JP"),
    ("Noto Serif JP", "Noto Serif JP"),
    ("Calibri", "Calibri"),
    ("Arial", "Arial"),
    ("Times New Roman", "Times New Roman"),
    ("Consolas", "Consolas"),
];

pub const SIZES: &[&str] = &[
    "6", "7", "8", "9", "10", "10.5", "11", "12", "14", "16", "18", "20", "22", "24", "28", "36",
    "48", "72",
];

pub const FORMATS: &[(&str, &str)] = &[
    ("general", "標準"),
    ("0", "数値"),
    ("#,##0", "桁区切り"),
    ("#,##0.00", "小数 2 桁"),
    ("\"¥\"#,##0", "通貨 (¥)"),
    ("\"¥\"#,##0;[Red]-\"¥\"#,##0", "通貨 (負数は赤)"),
    ("0%", "パーセント"),
    ("0.0%", "パーセント (小数 1 桁)"),
    ("yyyy/m/d", "日付"),
    ("yyyy\"年\"m\"月\"d\"日\"", "日付 (年月日)"),
    ("m/d", "月/日"),
    ("h:mm", "時刻"),
    ("yyyy/m/d h:mm", "日時"),
    ("0.00E+00", "指数"),
    ("@", "文字列"),
];

pub const LINES: &[(Line, &str)] = &[
    (Line::Thin, "細線"),
    (Line::Hair, "極細線"),
    (Line::Dotted, "点線"),
    (Line::Dashed, "破線"),
    (Line::DashDot, "一点鎖線"),
    (Line::DashDotDot, "二点鎖線"),
    (Line::Medium, "中太線"),
    (Line::MediumDashed, "中太破線"),
    (Line::MediumDashDot, "中太一点鎖線"),
    (Line::MediumDashDotDot, "中太二点鎖線"),
    (Line::SlantDashDot, "斜め一点鎖線"),
    (Line::Thick, "太線"),
    (Line::Double, "二重線"),
];

/// Small inline icons (24×24 viewBox, stroke = currentColor).
fn icon(name: &str) -> &'static str {
    match name {
        "undo" => r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10a6 6 0 0 1 0 12h-3"/>"#,
        "redo" => r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H10a6 6 0 0 0 0 12h3"/>"#,
        "left" => r#"<path d="M4 6h16M4 10h10M4 14h16M4 18h10"/>"#,
        "center" => r#"<path d="M4 6h16M7 10h10M4 14h16M7 18h10"/>"#,
        "right" => r#"<path d="M4 6h16M10 10h10M4 14h16M10 18h10"/>"#,
        "top" => r#"<path d="M4 4h16"/><path d="M12 20V8m-4 4 4-4 4 4"/>"#,
        "middle" => r#"<path d="M4 12h16"/><path d="M12 3v5m-3-2 3 2 3-2M12 21v-5m-3 2 3-2 3 2"/>"#,
        "bottom" => r#"<path d="M4 20h16"/><path d="M12 4v12m-4-4 4 4 4-4"/>"#,
        "wrap" => r#"<path d="M4 6h16M4 12h13a3 3 0 0 1 0 6h-4m2-2-2 2 2 2M4 18h5"/>"#,
        "merge" => {
            r#"<rect x="3" y="5" width="18" height="14" rx="1"/><path d="m8 12 3-2v4zm8 0-3-2v4z"/>"#
        }
        "border" => {
            r#"<rect x="4" y="4" width="16" height="16"/><path d="M4 12h16M12 4v16" stroke-dasharray="2 2"/>"#
        }
        "fill" => {
            r#"<path d="m5 11 7-7 7 7-7 7z"/><path d="M20 15s2 2.5 2 3.5a2 2 0 0 1-4 0c0-1 2-3.5 2-3.5"/>"#
        }
        "color" => r#"<path d="m6 18 6-14 6 14M8.5 12h7"/>"#,
        "sum" => r#"<path d="M18 5H6l6 7-6 7h12"/>"#,
        "chart" => {
            r#"<path d="M4 20V4M4 20h16"/><rect x="7" y="11" width="3" height="6"/><rect x="12" y="7" width="3" height="10"/><rect x="17" y="13" width="3" height="4"/>"#
        }
        "image" => {
            r#"<rect x="3" y="5" width="18" height="14" rx="2"/><circle cx="9" cy="10" r="2"/><path d="m21 17-5-5-9 7"/>"#
        }
        "diagram" => {
            r#"<rect x="3" y="4" width="7" height="5" rx="1"/><rect x="14" y="15" width="7" height="5" rx="1"/><path d="M6.5 9v4.5h11V15"/>"#
        }
        "freeze" => {
            r#"<rect x="3" y="3" width="18" height="18"/><path d="M3 9h18M9 3v18" stroke-width="2.5"/>"#
        }
        "grid" => r#"<path d="M3 3h18v18H3zM3 9h18M3 15h18M9 3v18M15 3v18"/>"#,
        "print" => {
            r#"<path d="M6 9V3h12v6M6 18H4v-7h16v7h-2"/><rect x="6" y="14" width="12" height="7"/>"#
        }
        "page" => r#"<path d="M6 2h9l5 5v15H6z"/><path d="M15 2v5h5M9 13h8M9 17h6"/>"#,
        "save" => r#"<path d="M5 3h12l4 4v14H5z"/><path d="M8 3v6h8V3M8 21v-7h8v7"/>"#,
        "open" => r#"<path d="M3 7V5h7l2 2h9v12H3z"/>"#,
        "rows" => r#"<path d="M3 5h18M3 12h18M3 19h18"/><path d="M12 8v8m-4-4h8"/>"#,
        _ => "",
    }
}

#[component]
pub fn Icon(name: String) -> Element {
    let body = icon(&name);
    rsx! {
        svg {
            class: "icon",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            dangerous_inner_html: "{body}",
        }
    }
}

/// A Mermaid chart built from the selection: first column labels, the other
/// columns series. The chart reads the cells live through `{{...}}`.
pub fn chart_from_selection(rect: Rect, header_row: bool, kind: &str) -> String {
    let first = if header_row && rect.rows() > 1 {
        rect.r1 + 1
    } else {
        rect.r1
    };
    let labels = Rect::new(first, rect.c1, rect.r2, rect.c1);
    if kind == "pie" {
        let values = Rect::new(first, rect.c1 + 1, rect.r2, rect.c1 + 1);
        return format!("pie\n{{{{pie {labels} {values}}}}}");
    }
    let mut code = String::from("xychart-beta\n");
    code.push_str(&format!("  x-axis {{{{{labels}}}}}\n"));
    for c in rect.c1 + 1..=rect.c2.max(rect.c1 + 1) {
        let series = Rect::new(first, c, rect.r2, c);
        code.push_str(&format!("  {kind} {{{{{series}}}}}\n"));
    }
    code.trim_end().to_string()
}

#[component]
pub fn Toolbar() -> Element {
    let mut app = use_context::<App>();
    let _rev = app.rev.read();
    let s = *app.sel.read();
    let si = app.si();
    let view = *app.view.read();
    let style = app.book.read().style(si, s.anchor.0, s.anchor.1);
    let frozen = app.book.read().frozen(si);
    let gridlines = app.book.read().show_gridlines(si);
    let can_undo = app.book.read().can_undo();
    let can_redo = app.book.read().can_redo();
    let mut line = use_signal(|| Line::Thin);
    let mut line_color = use_signal(|| "#000000".to_string());
    let mut font_color = use_signal(|| "#C00000".to_string());
    let mut fill_color = use_signal(|| "#FFF2CC".to_string());
    let mut open_menu = use_signal(|| None::<&'static str>);
    let menu = *open_menu.read();
    let mut toggle_menu = move |name: &'static str| {
        let cur = *open_menu.peek();
        open_menu.set(if cur == Some(name) { None } else { Some(name) });
    };
    let edge = move || Some(Edge::new(*line.peek(), &line_color.peek()));
    let pressed = |on: bool| if on { "tb on" } else { "tb" };
    let mut fonts: Vec<(String, String)> = FONTS
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    if !fonts.iter().any(|(f, _)| *f == style.font) {
        fonts.insert(0, (style.font.clone(), style.font.clone()));
    }
    let size_text = {
        let t = format!("{:.2}", style.size);
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let format_known = FORMATS.iter().any(|(f, _)| *f == style.format);
    let grid = view == View::Grid;

    rsx! {
        div { class: "toolbar-shell",
        div { class: "toolbar", role: "toolbar", aria_label: "表のツール", onmousedown: move |e| e.stop_propagation(),
            div { class: "group",
                div { class: "dropdown",
                    button { class: "tb wide", onclick: move |_| toggle_menu("file"), "ファイル ▾" }
                    if menu == Some("file") {
                        div { class: "menu", onmounted: move |_| crate::js::place_menu(), onclick: move |_| open_menu.set(None),
                            button { onclick: move |_| crate::files::new_document(app), "新規" }
                            button { onclick: move |_| crate::files::open(), "開く… (Ctrl+O)" }
                            button { onclick: move |_| crate::files::save(app, false), "保存 (Ctrl+S)" }
                            button { onclick: move |_| crate::files::save(app, true), "名前を付けて保存…" }
                            hr {}
                            button { onclick: move |_| crate::files::export(app, Export::Xlsx), "Excel (.xlsx) に書き出し" }
                            button { onclick: move |_| crate::files::export(app, Export::Pdf), "PDF に書き出し" }
                            button { onclick: move |_| crate::files::export(app, Export::StandardMarkdown), "標準 Markdown に書き出し" }
                            button { onclick: move |_| crate::files::export(app, Export::CompactMarkdown), "方眼紙を畳んで Markdown に書き出し" }
                            button { onclick: move |_| crate::files::export(app, Export::Html), "HTML に書き出し" }
                            button { onclick: move |_| crate::files::export(app, Export::Package), "画像ごと .zip に書き出し" }
                            hr {}
                            button { onclick: move |_| app.dialog.set(Dialog::PageSetup), "ページ設定…" }
                            button { onclick: move |_| crate::files::print(app), "印刷… (Ctrl+P)" }
                            hr {}
                            button {
                                onclick: move |_| {
                                    let multi = app.book.peek().doc().parts.len() > 1;
                                    app.change(|b| if multi { b.join_pages() } else { b.split_pages() });
                                    let n = app.book.peek().doc().parts.len();
                                    app.status.set(if n > 1 { format!("{n} 個のファイル (1.md…{n}.md) に分割しました") } else { "1 つのファイルにまとめました".into() });
                                },
                                "ページごとにファイル分割 / 結合"
                            }
                        }
                    }
                }
                button { class: "tb", title: "元に戻す (Ctrl+Z)", disabled: !can_undo, onclick: move |_| app.undo(), Icon { name: "undo" } }
                button { class: "tb", title: "やり直し (Ctrl+Y)", disabled: !can_redo, onclick: move |_| app.redo(), Icon { name: "redo" } }
            }
            if grid {
                div { class: "group",
                    select {
                        class: "font-select",
                        title: "フォント",
                        value: "{style.font}",
                        onchange: move |e| app.format(vec![Decl::Font(e.value())]),
                        for (value, label) in fonts {
                            option { value: "{value}", selected: value == style.font, "{label}" }
                        }
                    }
                    input {
                        class: "size-input",
                        title: "フォントサイズ",
                        list: "mdxl-sizes",
                        value: "{size_text}",
                        onchange: move |e| {
                            if let Ok(v) = e.value().trim().parse::<f64>()
                                && (1.0..=409.0).contains(&v)
                            {
                                app.format(vec![Decl::Size((v * 100.0).round() as u32)]);
                            }
                            crate::js::focus_input();
                        },
                    }
                    datalist { id: "mdxl-sizes",
                        for sz in SIZES {
                            option { value: "{sz}" }
                        }
                    }
                    button { class: pressed(style.bold), title: "太字 (Ctrl+B)", onclick: move |_| app.toggle("bold"), b { "B" } }
                    button { class: pressed(style.italic), title: "斜体 (Ctrl+I)", onclick: move |_| app.toggle("italic"), i { "I" } }
                    button { class: pressed(style.underline > 0), title: "下線 (Ctrl+U)", onclick: move |_| app.toggle("underline"), u { "U" } }
                    button { class: pressed(style.strike), title: "取り消し線 (Ctrl+5)", onclick: move |_| app.toggle("strike"), s { "S" } }
                    div { class: "split",
                        button {
                            class: "tb",
                            title: "フォントの色",
                            onclick: move |_| app.format(vec![Decl::Color(Some(font_color.peek().clone()))]),
                            Icon { name: "color" }
                            span { class: "swatch", style: "background:{font_color}" }
                        }
                        input {
                            r#type: "color",
                            class: "color-pick",
                            value: "{font_color}",
                            title: "色を選ぶ",
                            onchange: move |e| {
                                let c = e.value().to_uppercase();
                                font_color.set(c.clone());
                                app.format(vec![Decl::Color(Some(c))]);
                            },
                        }
                    }
                    div { class: "split",
                        button {
                            class: "tb",
                            title: "塗りつぶしの色",
                            onclick: move |_| app.format(vec![Decl::Fill(Some(fill_color.peek().clone()))]),
                            Icon { name: "fill" }
                            span { class: "swatch", style: "background:{fill_color}" }
                        }
                        input {
                            r#type: "color",
                            class: "color-pick",
                            value: "{fill_color}",
                            title: "色を選ぶ",
                            onchange: move |e| {
                                let c = e.value().to_uppercase();
                                fill_color.set(c.clone());
                                app.format(vec![Decl::Fill(Some(c))]);
                            },
                        }
                        button { class: "tb small", title: "塗りつぶしなし", onclick: move |_| app.format(vec![Decl::Fill(None)]), "✕" }
                    }
                }
                div { class: "group",
                    button { class: pressed(style.halign == HAlign::Left), title: "左揃え", onclick: move |_| app.format(vec![Decl::Align(HAlign::Left)]), Icon { name: "left" } }
                    button { class: pressed(style.halign == HAlign::Center), title: "中央揃え", onclick: move |_| app.format(vec![Decl::Align(HAlign::Center)]), Icon { name: "center" } }
                    button { class: pressed(style.halign == HAlign::Right), title: "右揃え", onclick: move |_| app.format(vec![Decl::Align(HAlign::Right)]), Icon { name: "right" } }
                    button { class: pressed(style.valign == VAlign::Top), title: "上揃え", onclick: move |_| app.format(vec![Decl::VAlign(VAlign::Top)]), Icon { name: "top" } }
                    button { class: pressed(style.valign == VAlign::Middle), title: "上下中央揃え", onclick: move |_| app.format(vec![Decl::VAlign(VAlign::Middle)]), Icon { name: "middle" } }
                    button { class: pressed(style.valign == VAlign::Bottom), title: "下揃え", onclick: move |_| app.format(vec![Decl::VAlign(VAlign::Bottom)]), Icon { name: "bottom" } }
                    button { class: pressed(style.wrap), title: "折り返して全体を表示", onclick: move |_| app.toggle("wrap"), Icon { name: "wrap" } }
                    button {
                        class: "tb",
                        title: "セルを結合して中央揃え",
                        onclick: move |_| {
                            let (si, r) = (app.si(), app.sel.peek().rect());
                            app.change(|b| b.toggle_merge(si, r));
                        },
                        Icon { name: "merge" }
                    }
                }
                div { class: "group",
                    div { class: "dropdown",
                        button { class: "tb", title: "罫線", onclick: move |_| toggle_menu("borders"), Icon { name: "border" } " ▾" }
                        if menu == Some("borders") {
                            div { class: "menu borders-menu", onmounted: move |_| crate::js::place_menu(),
                                div { class: "menu-row",
                                    label { "線" }
                                    select {
                                        onchange: move |e| {
                                            if let Some(l) = Line::parse(&e.value()) {
                                                line.set(l);
                                            }
                                        },
                                        for (l, label) in LINES {
                                            option { value: "{l.name()}", selected: *l == *line.read(), "{label}" }
                                        }
                                    }
                                    input { r#type: "color", value: "{line_color}", onchange: move |e| line_color.set(e.value().to_uppercase()) }
                                }
                                div { onclick: move |_| open_menu.set(None),
                                    button { onclick: move |_| app.borders(Borders::Bottom, edge()), "下罫線" }
                                    button { onclick: move |_| app.borders(Borders::Top, edge()), "上罫線" }
                                    button { onclick: move |_| app.borders(Borders::Left, edge()), "左罫線" }
                                    button { onclick: move |_| app.borders(Borders::Right, edge()), "右罫線" }
                                    hr {}
                                    button { onclick: move |_| app.borders(Borders::All, edge()), "格子" }
                                    button { onclick: move |_| app.borders(Borders::Outside, edge()), "外枠" }
                                    button { onclick: move |_| app.borders(Borders::Inside, edge()), "内側" }
                                    button { onclick: move |_| app.borders(Borders::InsideHorizontal, edge()), "内側横線" }
                                    button { onclick: move |_| app.borders(Borders::InsideVertical, edge()), "内側縦線" }
                                    button { onclick: move |_| app.borders(Borders::Outside, Some(Edge::new(Line::Thick, &line_color.peek()))), "太い外枠" }
                                    button { onclick: move |_| app.borders(Borders::Bottom, Some(Edge::new(Line::Double, &line_color.peek()))), "下二重罫線" }
                                    button { onclick: move |_| app.format(vec![Decl::DiagDown(edge())]), "斜線 (右下がり)" }
                                    button { onclick: move |_| app.format(vec![Decl::DiagUp(edge())]), "斜線 (右上がり)" }
                                    hr {}
                                    button { onclick: move |_| app.borders(Borders::None, None), "枠なし" }
                                }
                            }
                        }
                    }
                    select {
                        class: "format-select",
                        title: "表示形式",
                        onchange: move |e| {
                            let v = e.value();
                            if v == "__more" {
                                app.dialog.set(Dialog::Format);
                            } else {
                                app.format(vec![Decl::Format(v)]);
                            }
                            crate::js::focus_input();
                        },
                        if !format_known {
                            option { value: "{style.format}", selected: true, "{style.format}" }
                        }
                        for (code, label) in FORMATS {
                            option { value: "{code}", selected: *code == style.format, "{label}" }
                        }
                        option { value: "__more", "その他の表示形式…" }
                    }
                    button { class: "tb", title: "セルの書式設定 (Ctrl+1)", onclick: move |_| app.dialog.set(Dialog::Format), "書式…" }
                }
                div { class: "group",
                    button { class: "tb", title: "合計 (Alt+=)", onclick: move |_| app.autosum(), Icon { name: "sum" } }
                    div { class: "dropdown",
                        button { class: "tb wide", onclick: move |_| toggle_menu("insert"), "挿入 ▾" }
                        if menu == Some("insert") {
                            div { class: "menu", onmounted: move |_| crate::js::place_menu(), onclick: move |_| open_menu.set(None),
                                button { onclick: move |_| app.insert(true), "行を挿入 (Ctrl++)" }
                                button { onclick: move |_| app.insert(false), "列を挿入" }
                                button { onclick: move |_| app.delete(true), "行を削除 (Ctrl+-)" }
                                button { onclick: move |_| app.delete(false), "列を削除" }
                                hr {}
                                button { onclick: move |_| insert_chart(app, "bar"), "縦棒グラフ（選択範囲から）" }
                                button { onclick: move |_| insert_chart(app, "line"), "折れ線グラフ（選択範囲から）" }
                                button { onclick: move |_| insert_chart(app, "pie"), "円グラフ（選択範囲から）" }
                                button { onclick: move |_| crate::dialogs::edit_mermaid(app, None), "図形・図 (Mermaid)…" }
                                button { onclick: move |_| crate::files::pick_image(), "画像…" }
                                hr {}
                                button {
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
                                    "シートを追加 (Shift+F11)"
                                }
                            }
                        }
                    }
                }
                div { class: "group",
                    button {
                        class: pressed(frozen != (0, 0)),
                        title: "ウィンドウ枠の固定（選択セルの左上で固定 / 解除）",
                        onclick: move |_| {
                            let si = app.si();
                            let (r, c) = app.sel.peek().anchor;
                            let frozen = app.book.peek().frozen(si);
                            let (fr, fc) = if frozen != (0, 0) { (0, 0) } else { (r - 1, c - 1) };
                            app.change(|b| b.set_freeze(si, fr, fc));
                        },
                        Icon { name: "freeze" }
                    }
                    button {
                        class: pressed(gridlines),
                        title: "枠線の表示",
                        onclick: move |_| {
                            let si = app.si();
                            let show = !app.book.peek().show_gridlines(si);
                            app.change(|b| b.set_gridlines(si, show));
                        },
                        Icon { name: "grid" }
                    }
                    button { class: "tb", title: "ページ設定", onclick: move |_| app.dialog.set(Dialog::PageSetup), Icon { name: "page" } }
                    button { class: "tb", title: "印刷 (Ctrl+P)", onclick: move |_| crate::files::print(app), Icon { name: "print" } }
                }
            }
        }
            div { class: "group views", role: "group", aria_label: "表示切替",
                button { class: if view == View::Grid { "view on" } else { "view" }, onclick: move |_| app.set_view(View::Grid), "表" }
                button { class: if view == View::Markdown { "view on" } else { "view" }, onclick: move |_| app.set_view(View::Markdown), "Markdown" }
                button { class: if view == View::Preview { "view on" } else { "view" }, onclick: move |_| app.set_view(View::Preview), "印刷プレビュー" }
                button { class: "tb", title: "ショートカット一覧", onclick: move |_| app.dialog.set(Dialog::Help), "?" }
            }
        }
        if menu.is_some() {
            div { class: "menu-backdrop", onclick: move |_| open_menu.set(None) }
        }
    }
}

pub fn insert_chart(app: App, kind: &str) {
    let si = app.si();
    let rect = app.sel.peek().rect();
    let rect = if rect.rows() * rect.cols() <= 1 || rect.is_full_cols() || rect.is_full_rows() {
        // No usable selection: use the data block around the active cell.
        let (er, ec) = app.book.peek().data_extent(si);
        Rect::new(1, 1, er.max(2), ec.clamp(2, 4))
    } else {
        rect
    };
    let header = matches!(
        app.book.peek().value(si, rect.r1, rect.c1 + 1),
        mdxl_core::Value::Text(_)
    );
    let code = chart_from_selection(rect, header, kind);
    let at = (rect.r1, rect.c2 + 2);
    let mut new_id = None;
    app.change(|b| {
        new_id = Some(b.add_object(si, ObjectKind::Mermaid { code }, at, Some((420.0, 280.0)))?);
        Ok(())
    });
    let mut object = app.object;
    object.set(new_id);
}

/// Items of the cell context menu.
#[component]
pub fn CellMenu(x: f64, y: f64) -> Element {
    let mut app = use_context::<App>();
    let close = move || {
        let mut menu = app.menu;
        menu.set(None);
        crate::js::focus_input();
    };
    rsx! {
        div { class: "menu context", onmounted: move |_| crate::js::place_menu(), style: "left:{x}px;top:{y}px", onmousedown: move |e| e.stop_propagation(),
            button { onclick: move |_| { app.copy(true); close(); }, "切り取り" }
            button { onclick: move |_| { app.copy(false); close(); }, "コピー" }
            button { onclick: move |_| { app.paste(String::new()); close(); }, "貼り付け（このアプリでコピーした内容）" }
            hr {}
            button { onclick: move |_| { app.insert(true); close(); }, "行を挿入" }
            button { onclick: move |_| { app.insert(false); close(); }, "列を挿入" }
            button { onclick: move |_| { app.delete(true); close(); }, "行を削除" }
            button { onclick: move |_| { app.delete(false); close(); }, "列を削除" }
            hr {}
            button { onclick: move |_| { app.clear(Clear::Contents); close(); }, "数式と値のクリア" }
            button { onclick: move |_| { app.clear(Clear::Formats); close(); }, "書式のクリア" }
            button { onclick: move |_| { app.clear(Clear::All); close(); }, "すべてクリア" }
            hr {}
            button {
                onclick: move |_| {
                    let (si, r) = (app.si(), app.sel.peek().rect());
                    app.change(|b| b.toggle_merge(si, r));
                    close();
                },
                "セルの結合 / 解除"
            }
            button {
                onclick: move |_| {
                    let (si, r) = (app.si(), app.sel.peek().rect());
                    app.change(|b| b.edit_sheet_meta(si, |m| m.print_area = Some(r)));
                    close();
                },
                "印刷範囲に設定"
            }
            button { onclick: move |_| { app.dialog.set(Dialog::Format); close(); }, "セルの書式設定… (Ctrl+1)" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charts_reference_the_selection() {
        let r = Rect::new(1, 1, 4, 3);
        assert_eq!(
            chart_from_selection(r, true, "bar"),
            "xychart-beta\n  x-axis {{A2:A4}}\n  bar {{B2:B4}}\n  bar {{C2:C4}}"
        );
        assert_eq!(
            chart_from_selection(r, true, "pie"),
            "pie\n{{pie A2:A4 B2:B4}}"
        );
        assert_eq!(
            chart_from_selection(Rect::new(2, 1, 3, 2), false, "line"),
            "xychart-beta\n  x-axis {{A2:A3}}\n  line {{B2:B3}}"
        );
    }
}
