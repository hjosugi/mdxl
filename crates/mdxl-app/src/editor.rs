//! Keyboard: the always-focused cell input, Excel's shortcuts, and the
//! formula bar.
//!
//! One textarea (`#mdxl-input`) keeps the focus while the grid is in use. It
//! sits invisibly over the active cell, so the first keystroke (including an
//! IME composition) lands in it and simply turns into the cell editor without
//! losing anything.

use dioxus::prelude::*;
use dioxus::prelude::{Key, Modifiers};
use mdxl_core::edit::{Borders, Clear};
use mdxl_core::refs::{
    MAX_COL, MAX_ROW, Rect, cell_name, parse_cell, parse_range, split_sheet_ref,
};
use mdxl_core::{Decl, Edge, Line};

use crate::state::{App, Dialog, EditMode, Editing, Sel};

fn ctrl(m: &Modifiers) -> bool {
    m.ctrl() || m.meta()
}

/// Excel's F4: cycles the reference just before the end of the text through
/// A1 → $A$1 → A$1 → $A1.
fn cycle_reference(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b' ' {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'$') {
        start -= 1;
    }
    let token = &text[start..end];
    let (row, col) = parse_cell(token)?;
    let name = cell_name(row, col);
    let letters: String = name
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let digits = &name[letters.len()..];
    let abs_col = token.starts_with('$');
    let abs_row = token[1..].contains('$');
    let next = match (abs_col, abs_row) {
        (false, false) => format!("${letters}${digits}"),
        (true, true) => format!("{letters}${digits}"),
        (false, true) => format!("${letters}{digits}"),
        (true, false) => format!("{letters}{digits}"),
    };
    Some(format!("{}{}{}", &text[..start], next, &text[end..]))
}

fn today_literal() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn now_literal() -> String {
    chrono::Local::now().format("%H:%M").to_string()
}

/// Moves the reference being "pointed at" while a formula is typed (Excel's
/// point mode: arrows after an operator insert a reference).
fn point(mut app: App, dr: i32, dc: i32) -> bool {
    let Some(mut e) = app.editing.peek().clone() else {
        return false;
    };
    if e.mode != EditMode::Enter {
        return false;
    }
    let (base_len, from) = match e.point {
        Some((len, cell)) => (len, cell),
        None => {
            if !app.wants_reference() {
                return false;
            }
            (e.text.len(), (e.row, e.col))
        }
    };
    let to = (
        (from.0 + dr).clamp(1, MAX_ROW),
        (from.1 + dc).clamp(1, MAX_COL),
    );
    e.text.truncate(base_len);
    e.text.push_str(&cell_name(to.0, to.1));
    e.point = Some((base_len, to));
    app.editing.set(Some(e));
    app.reveal(to.0, to.1);
    true
}

/// Handles a key press on the grid (cell input focused).
pub fn grid_key(mut app: App, e: &Event<KeyboardData>) {
    let data = e.data();
    if data.is_composing() || !matches!(*app.dialog.peek(), Dialog::None) {
        return;
    }
    let key = data.key();
    let m = data.modifiers();
    let editing = app.editing.peek().clone();

    if ctrl(&m)
        && let Key::Character(ch) = &key
        && ch.eq_ignore_ascii_case("s")
    {
        e.prevent_default();
        crate::files::save(app, m.shift());
        return;
    }
    if let Some(ed) = editing {
        match key {
            Key::Enter if m.alt() => {
                e.prevent_default();
                crate::js::run("document.execCommand('insertText', false, '\\n')");
            }
            Key::Enter if ctrl(&m) => {
                e.prevent_default();
                fill_selection(app, &ed);
            }
            Key::Enter => {
                e.prevent_default();
                app.commit_edit(if m.shift() { -1 } else { 1 }, 0);
            }
            Key::Tab => {
                e.prevent_default();
                app.commit_edit(0, if m.shift() { -1 } else { 1 });
            }
            Key::Escape => {
                e.prevent_default();
                app.cancel_edit();
            }
            Key::F2 => {
                e.prevent_default();
                let mut ed = ed;
                ed.mode = if ed.mode == EditMode::Enter {
                    EditMode::Edit
                } else {
                    EditMode::Enter
                };
                app.editing.set(Some(ed));
            }
            Key::F4 => {
                e.prevent_default();
                if let Some(t) = cycle_reference(&ed.text) {
                    app.editing.set(Some(Editing {
                        text: t,
                        point: None,
                        ..ed
                    }));
                }
            }
            Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
                if ed.mode == EditMode::Enter =>
            {
                let (dr, dc) = match key {
                    Key::ArrowUp => (-1, 0),
                    Key::ArrowDown => (1, 0),
                    Key::ArrowLeft => (0, -1),
                    _ => (0, 1),
                };
                e.prevent_default();
                if !point(app, dr, dc) {
                    app.commit_edit(dr, dc);
                }
            }
            _ => {
                // Any other key ends point mode; the text is edited normally.
                if ed.point.is_some()
                    && !matches!(key, Key::Shift | Key::Control | Key::Alt | Key::Meta)
                {
                    app.editing.set(Some(Editing { point: None, ..ed }));
                }
            }
        }
        return;
    }

    let si = app.si();
    let s = *app.sel.peek();
    let shift = m.shift();
    let prevent = || e.prevent_default();
    let mut handled = true;
    match &key {
        Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight => {
            let (dr, dc) = match key {
                Key::ArrowUp => (-1, 0),
                Key::ArrowDown => (1, 0),
                Key::ArrowLeft => (0, -1),
                _ => (0, 1),
            };
            if ctrl(&m) {
                let (r, c) = app.book.peek().jump(si, s.cursor.0, s.cursor.1, dr, dc);
                if shift {
                    app.extend_to(r, c)
                } else {
                    app.select(r, c)
                }
            } else {
                app.step(dr, dc, shift);
            }
        }
        Key::Enter | Key::Tab => {
            let delta = if shift { -1 } else { 1 };
            let (dr, dc) = if key == Key::Enter {
                (delta, 0)
            } else {
                (0, delta)
            };
            if !app.advance_selection(dr, dc) {
                app.step(dr, dc, false);
            }
        }
        Key::Home if ctrl(&m) => app.select(1, 1),
        Key::Home => app.select(s.cursor.0, 1),
        Key::End if ctrl(&m) => {
            let (r, c) = app.book.peek().data_extent(si);
            app.select(r.max(1), c.max(1));
        }
        Key::PageDown if ctrl(&m) => {
            let n = app.book.peek().sheet_count();
            if si + 1 < n {
                app.switch_sheet(si + 1);
            }
        }
        Key::PageUp if ctrl(&m) => {
            if si > 0 {
                app.switch_sheet(si - 1);
            }
        }
        Key::PageDown | Key::PageUp => {
            let rows = ((app.viewport.peek().1 / *app.zoom.peek()) / 20.0)
                .floor()
                .max(1.0) as i32;
            app.step(if key == Key::PageDown { rows } else { -rows }, 0, shift);
        }
        Key::F2 => app.begin_edit(None, EditMode::Edit, false),
        Key::F11 if shift => {
            let mut new = None;
            app.change(|b| {
                new = Some(b.add_sheet()?);
                Ok(())
            });
            if let Some(si) = new {
                app.switch_sheet(si);
            }
        }
        Key::Delete => app.clear(Clear::Contents),
        Key::Backspace => {
            app.clear(Clear::Contents);
            app.begin_edit(Some(String::new()), EditMode::Enter, false);
        }
        Key::Escape => {
            app.clip.set(None);
            app.object.set(None);
        }
        Key::Character(ch) if ctrl(&m) => {
            let lower = ch.to_lowercase();
            match (lower.as_str(), shift) {
                ("c", _) => app.copy(false),
                ("x", _) => app.copy(true),
                ("v", _) => handled = false, // The paste event brings the text.
                ("z", false) => app.undo(),
                ("z", true) | ("y", _) => app.redo(),
                ("b", _) | ("2", false) => app.toggle("bold"),
                ("i", _) | ("3", false) => app.toggle("italic"),
                ("u", _) | ("4", false) => app.toggle("underline"),
                ("5", false) => app.toggle("strike"),
                ("1", false) => app.dialog.set(Dialog::Format),
                ("a", _) => app.sel.set(Sel {
                    anchor: (1, 1),
                    cursor: (MAX_ROW, MAX_COL),
                    range: None,
                    full_rows: true,
                    full_cols: true,
                }),
                ("d", _) => {
                    let rect = s.rect();
                    app.change(|b| b.fill(si, rect, true));
                }
                ("r", _) => {
                    let rect = s.rect();
                    app.change(|b| b.fill(si, rect, false));
                }
                (" ", _) => app.sel.set(Sel {
                    anchor: (1, s.anchor.1),
                    cursor: (MAX_ROW, s.cursor.1),
                    range: None,
                    full_rows: false,
                    full_cols: true,
                }),
                (";", _) => {
                    let t = today_literal();
                    app.change(|b| b.set_cell(si, s.anchor.0, s.anchor.1, &t));
                }
                (":", _) | ("*", _) => {
                    let t = now_literal();
                    app.change(|b| b.set_cell(si, s.anchor.0, s.anchor.1, &t));
                }
                ("+", _) | ("=", true) => {
                    if s.full_cols {
                        app.insert(false)
                    } else {
                        app.insert(true)
                    }
                }
                ("-", _) => {
                    if s.full_cols {
                        app.delete(false)
                    } else {
                        app.delete(true)
                    }
                }
                ("9", false) => {
                    let r = s.rect();
                    app.change(|b| b.set_rows_hidden(si, r.r1, r.r2.min(r.r1 + 100_000), true));
                }
                ("9", true) | ("(", _) => {
                    let r = s.rect();
                    app.change(|b| b.set_rows_hidden(si, r.r1, r.r2.min(r.r1 + 100_000), false));
                }
                ("0", false) => {
                    let r = s.rect();
                    app.change(|b| b.set_cols_hidden(si, r.c1, r.c2, true));
                }
                ("0", true) | (")", _) => {
                    let r = s.rect();
                    app.change(|b| b.set_cols_hidden(si, r.c1, r.c2, false));
                }
                ("$", _) | ("4", true) => app.format(vec![Decl::Format("\"¥\"#,##0".into())]),
                ("%", _) | ("5", true) => app.format(vec![Decl::Format("0%".into())]),
                ("#", _) | ("3", true) => app.format(vec![Decl::Format("yyyy/m/d".into())]),
                ("@", _) | ("2", true) => app.format(vec![Decl::Format("h:mm".into())]),
                ("!", _) | ("1", true) => app.format(vec![Decl::Format("#,##0.00".into())]),
                ("~", _) | ("^", _) | ("6", true) => {
                    app.format(vec![Decl::Format("general".into())])
                }
                ("&", _) | ("7", true) => {
                    app.borders(Borders::Outside, Some(Edge::new(Line::Thin, "#000000")))
                }
                ("_", _) => app.borders(Borders::None, None),
                ("s", _) => crate::files::save(app, false),
                ("o", _) => crate::files::open(),
                ("p", _) => crate::files::print(app),
                _ => handled = false,
            }
        }
        Key::Character(ch) if m.alt() && (ch == "=" || ch == "-") => app.autosum(),
        Key::Character(ch) if ch == " " && shift => app.sel.set(Sel {
            anchor: (s.anchor.0, 1),
            cursor: (s.cursor.0, MAX_COL),
            range: None,
            full_rows: true,
            full_cols: false,
        }),
        _ => handled = false,
    }
    if handled {
        prevent();
    }
}

/// Ctrl+Enter: writes the entry into every selected cell (formulas adjust).
fn fill_selection(mut app: App, ed: &Editing) {
    app.editing.set(None);
    let si = app.si();
    let rect = app.sel.peek().rect();
    let text = ed.text.clone();
    let (row, col) = (ed.row, ed.col);
    app.change(|b| {
        b.transact(|b| {
            b.set_cell(si, row, col, &text)?;
            if rect.rows() * rect.cols() > 1 && !rect.is_full_cols() && !rect.is_full_rows() {
                let clip = b.copy(si, Rect::cell(row, col), false)?;
                b.paste(si, rect, &clip)?;
            }
            Ok(())
        })
    });
    crate::js::focus_input();
}

/// The in-grid input. Its position and look come from the parent; the
/// element itself never changes, so focus and IME state survive.
#[component]
pub fn CellInput(style: String, editing: bool) -> Element {
    let mut app = use_context::<App>();
    let text = app
        .editing
        .read()
        .as_ref()
        .filter(|e| !e.in_bar)
        .map(|e| e.text.clone())
        .unwrap_or_default();
    let selection = *app.sel.read();
    let book = app.book.read();
    let (r, c) = selection.anchor;
    let input_label = format!(
        "{} {} {}",
        book.sheet_name(app.si()),
        cell_name(r, c),
        book.display(app.si(), r, c)
    );
    drop(book);
    let class = if editing {
        "cell-input editing"
    } else {
        "cell-input"
    };
    rsx! {
        textarea {
            id: "mdxl-input",
            aria_label: "{input_label}",
            class: "{class}",
            style: "{style}",
            value: "{text}",
            spellcheck: "false",
            autocomplete: "off",
            autocapitalize: "off",
            "autocorrect": "off",
            wrap: "soft",
            onmousedown: move |e| { if editing { e.stop_propagation(); } },
            onkeydown: move |e| grid_key(app, &e),
            oninput: move |e| {
                let value = e.value();
                let current = app.editing.peek().clone();
                match current {
                    Some(mut ed) if !ed.in_bar => {
                        ed.text = value;
                        ed.point = None;
                        app.editing.set(Some(ed));
                    }
                    Some(_) => {}
                    None => {
                        // Typing on a selected cell replaces its content.
                        let (row, col) = app.sel.peek().anchor;
                        app.editing.set(Some(Editing { row, col, text: value, mode: EditMode::Enter, in_bar: false, point: None }));
                    }
                }
            },
            oncompositionstart: move |_| {
                if app.editing.peek().is_none() {
                    let (row, col) = app.sel.peek().anchor;
                    app.editing.set(Some(Editing { row, col, text: String::new(), mode: EditMode::Enter, in_bar: false, point: None }));
                }
            },
        }
    }
}

/// Name box, function button and formula input above the grid.
#[component]
pub fn FormulaBar() -> Element {
    let mut app = use_context::<App>();
    let _rev = app.rev.read();
    let reference = app.active_ref();
    let s = *app.sel.read();
    let si = app.si();
    let editing = app.editing.read().clone();
    let text = match &editing {
        Some(e) => e.text.clone(),
        None => app.book.read().edit_text(si, s.anchor.0, s.anchor.1),
    };
    let (row, col) = s.anchor;
    let options = app.book.read().list_options(si, row, col);
    let note = app
        .book
        .read()
        .meta(si)
        .and_then(|m| m.features.notes.get(&(row, col)))
        .map(|n| n.text.clone())
        .unwrap_or_default();
    let mut show_note = use_signal(|| false);
    let mut name_text = use_signal(String::new);
    let mut name_focus = use_signal(|| false);
    let shown_name = if *name_focus.read() {
        name_text.read().clone()
    } else {
        reference.clone()
    };

    rsx! {
        div { class: "formula-bar",
            input {
                class: "name-box",
                value: "{shown_name}",
                title: "名前ボックス（セル番地を入力して Enter で移動）",
                onfocus: move |_| {
                    name_text.set(app.active_ref());
                    name_focus.set(true);
                },
                onblur: move |_| name_focus.set(false),
                oninput: move |e| name_text.set(e.value()),
                onkeydown: move |e| {
                    match e.data().key() {
                        Key::Enter => {
                            e.prevent_default();
                            let t = name_text.peek().trim().to_string();
                            let (sheet, rest) = split_sheet_ref(&t);
                            if let Some(name) = sheet
                                && let Some(idx) = app.book.peek().sheet_index_by_name(&name)
                            {
                                app.switch_sheet(idx);
                            }
                            if let Some(r) = parse_range(rest) {
                                app.sel.set(Sel { anchor: (r.r1, r.c1), cursor: (r.r2, r.c2), range: None, full_rows: r.is_full_rows(), full_cols: r.is_full_cols() });
                                app.reveal(r.r1, r.c1);
                            } else {
                                app.status.set(format!("「{t}」はセル番地として読めません"));
                            }
                            name_focus.set(false);
                            crate::js::focus_input();
                        }
                        Key::Escape => {
                            name_focus.set(false);
                            crate::js::focus_input();
                        }
                        _ => {}
                    }
                },
            }
            button {
                class: "fx",
                title: "関数を挿入（AutoSum: Alt+=）",
                onclick: move |_| app.autosum(),
                "fx"
            }
            textarea {
                class: "formula-input",
                aria_label: "数式バー",
                rows: "1",
                value: "{text}",
                spellcheck: "false",
                onfocus: move |_| {
                    let current = app.editing.peek().clone();
                    if current.is_none() {
                        app.begin_edit(None, EditMode::Edit, true);
                    } else if let Some(mut ed) = current {
                        ed.in_bar = true;
                        ed.mode = EditMode::Edit;
                        app.editing.set(Some(ed));
                    }
                },
                oninput: move |e| {
                    let value = e.value();
                    let current = app.editing.peek().clone();
                    match current {
                        Some(mut ed) => {
                            ed.text = value;
                            ed.in_bar = true;
                            app.editing.set(Some(ed));
                        }
                        None => {
                            let (row, col) = app.sel.peek().anchor;
                            app.editing.set(Some(Editing { row, col, text: value, mode: EditMode::Edit, in_bar: true, point: None }));
                        }
                    }
                },
                onkeydown: move |e| {
                    let m = e.data().modifiers();
                    match e.data().key() {
                        Key::Enter if m.alt() => {}
                        Key::Enter => {
                            e.prevent_default();
                            app.commit_edit(if m.shift() { -1 } else { 1 }, 0);
                        }
                        Key::Tab => {
                            e.prevent_default();
                            app.commit_edit(0, if m.shift() { -1 } else { 1 });
                        }
                        Key::Escape => {
                            e.prevent_default();
                            app.cancel_edit();
                        }
                        Key::F4 => {
                            e.prevent_default();
                            let current = app.editing.peek().clone();
                            if let Some(ed) = current
                                && let Some(t) = cycle_reference(&ed.text)
                            {
                                app.editing.set(Some(Editing { text: t, ..ed }));
                            }
                        }
                        _ => {}
                    }
                },
            }
            if let Some(options) = options {
                select { class: "cell-options", title: "選択肢", aria_label: "選択肢", value: "{text}",
                    onchange: move |e| { app.change(|b| b.set_cell(si, row, col, &e.value())); },
                    option { value: "", selected: text.is_empty(), "" }
                    if !text.is_empty() && !options.contains(&text) {
                        option { value: "{text}", selected: true, "{text}" }
                    }
                    for v in options { option { value: "{v}", selected: v == text, "{v}" } }
                }
            }
            button { class: "note-toggle", title: "選択セルのメモ", aria_expanded: *show_note.read(),
                onclick: move |_| { let next = !*show_note.peek(); show_note.set(next); }, "メモ" }
        }
        if *show_note.read() {
            label { class: "note-editor", "セルのメモ",
                textarea { key: "{si}-{row}-{col}", aria_label: "セルのメモ", value: "{note}", rows: "1",
                    oninput: move |e| { app.change(|b| b.set_note(si, row, col, e.value())); } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f4_cycles_references() {
        assert_eq!(cycle_reference("=A1").as_deref(), Some("=$A$1"));
        assert_eq!(cycle_reference("=$A$1").as_deref(), Some("=A$1"));
        assert_eq!(cycle_reference("=A$1").as_deref(), Some("=$A1"));
        assert_eq!(cycle_reference("=$A1").as_deref(), Some("=A1"));
        assert_eq!(cycle_reference("=SUM(B2"), Some("=SUM($B$2".to_string()));
        assert_eq!(cycle_reference("=1+"), None);
    }
}
