use mdxl_core::{Book, Value};

#[test]
fn grid_paper_form_round_trip() {
    let book = Book::from_markdown(include_str!("../../../examples/form.md")).unwrap();
    let (bytes, _) = mdxl_xlsx::export_xlsx_with_report(&book).unwrap();
    let (again, _) = mdxl_xlsx::import_xlsx_with_report(&bytes).unwrap();
    assert_eq!(again.sheet_count(), 2);
    assert_eq!(again.value(1, 4, 2), Value::Number(24690.0));
    assert_eq!(again.merges(0), book.merges(0));
    assert_eq!(again.style(0, 3, 5), book.style(0, 3, 5));
    assert_eq!(
        again.meta(0).unwrap().print_area,
        book.meta(0).unwrap().print_area
    );
    for si in 0..book.sheet_count() {
        assert_eq!(
            again.meta(si).unwrap().page.over(&again.doc().page),
            book.meta(si).unwrap().page.over(&book.doc().page)
        );
        assert_eq!(again.is_sheet_hidden(si), book.is_sheet_hidden(si));
    }
    let stable = mdxl_xlsx::import_xlsx(&mdxl_xlsx::export_xlsx(&again).unwrap()).unwrap();
    assert_eq!(stable.to_markdown(), again.to_markdown());
}

#[test]
fn native_excel_rules_notes_patterns_and_rich_strings_survive() {
    let book = Book::from_markdown(include_str!("../../../examples/order.md")).unwrap();
    assert!(book.warnings.is_empty(), "{:?}", book.warnings);
    let md = Book::from_markdown(&book.to_markdown()).unwrap();
    let (bytes, notes) = mdxl_xlsx::export_xlsx_with_report(&md).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let (mut imported, notes) = mdxl_xlsx::import_xlsx_with_report(&bytes).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let f = &imported.meta(0).unwrap().features;
    let original = &book.meta(0).unwrap().features;
    assert_eq!(f.notes, original.notes);
    assert_eq!(f.patterns, original.patterns);
    assert_eq!(f.rich, original.rich);
    assert_eq!(f.lists, original.lists);
    assert_eq!(f.conditions, original.conditions);
    assert_eq!(imported.list_options(0, 2, 2).unwrap(), ["確認中", "確定"]);
    assert_eq!(
        imported.display_style(0, 2, 4).fill.as_deref(),
        Some("#FFC7CE")
    );
    imported.set_cell(0, 2, 3, "2").unwrap();
    assert_eq!(imported.display(1, 2, 2), "2800");
    assert_ne!(
        imported.display_style(0, 2, 4).fill.as_deref(),
        Some("#FFC7CE")
    );
}
