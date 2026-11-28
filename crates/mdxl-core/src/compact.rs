//! A value-oriented view of grid-paper forms. A worksheet's coordinates remain untouched.
use crate::{Book, Input, Rect};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn sheet(book: &Book, si: u32) -> String {
    let Some(ws) = book.ws(si) else {
        return String::new();
    };
    let area = book.print_rect(si);
    let merges = book.merges(si);
    // One entry per logical field. Keep blank bordered inputs even when all
    // their physical columns are narrow layout cells.
    let mut rows = BTreeMap::<i32, BTreeMap<i32, String>>::new();
    let mut occupied = BTreeSet::new();
    for (r, c, _) in ws.sheet_data.cells() {
        if !area.contains(r, c) || book.is_col_hidden(si, c) || book.is_row_hidden(si, r) {
            continue;
        }
        if merges
            .iter()
            .any(|m| m.contains(r, c) && (m.r1, m.c1) != (r, c))
        {
            continue;
        }
        let st = book.style(si, r, c);
        let blank = matches!(book.input(si, r, c), Input::Empty);
        if !blank
            || st.left.is_some()
            || st.right.is_some()
            || st.top.is_some()
            || st.bottom.is_some()
        {
            occupied.insert(r);
        }
        if !blank || (st.left.is_some() && (st.top.is_some() || st.bottom.is_some())) {
            rows.entry(r).or_default().insert(c, book.display(si, r, c));
        }
    }
    for Rect { r1, c1, r2, .. } in merges {
        if area.contains(r1, c1) && !book.is_row_hidden(si, r1) && !book.is_col_hidden(si, c1) {
            rows.entry(r1).or_default().entry(c1).or_default();
            // The boundary after a vertically merged field keeps its section together.
            occupied.extend(r1..=r2.min(area.r2));
        }
    }
    let mut groups = Vec::new();
    let mut section = Vec::new();
    let mut prev = None;
    for (r, fields) in rows {
        if let Some(last) = prev
            && r > last + 1
            && occupied.range(last + 1..r).count() < (r - last - 1) as usize
        {
            groups.push(std::mem::take(&mut section));
        }
        section.push(fields);
        prev = Some(r);
    }
    groups.push(section);
    let mut out = Vec::new();
    for section in groups {
        if !section
            .iter()
            .flat_map(|r| r.values())
            .any(|v| !v.is_empty())
        {
            continue;
        }
        let cols = section
            .iter()
            .flat_map(|r| r.keys().copied())
            .collect::<BTreeSet<_>>();
        let mut lines = Vec::new();
        for fields in section {
            let cells = cols
                .iter()
                .map(|c| {
                    fields
                        .get(c)
                        .map_or(String::new(), |v| super::stdmd::escape_cell(v))
                })
                .collect::<Vec<_>>();
            lines.push(format!("| {} |", cells.join(" | ")));
            if lines.len() == 1 {
                lines.push(format!("|{}|", vec!["---"; cols.len()].join("|")));
            }
        }
        out.push(lines.join("\n"));
    }
    out.join("\n\n")
}

#[test]
fn compact_preserves_inputs_and_emits_one_column_per_field() {
    let original = "| 金額 | | | 個数 | | | 合計 |\n|---|---|---|---|---|---|---|\n| 12 | | | 3 | | | `=A2*D2` |\n<!-- mdxl merge: A1:C1 D1:F1 -->";
    let book = Book::from_markdown(original).unwrap();
    let before = book.to_markdown();
    let compact = sheet(&book, 0);
    assert_eq!(
        compact,
        "| 金額 | 個数 | 合計 |\n|---|---|---|\n| 12 | 3 | 36 |"
    );
    assert_eq!(before, book.to_markdown());
}
