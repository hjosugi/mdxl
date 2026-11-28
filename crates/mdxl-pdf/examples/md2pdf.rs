//! Converts an mdxl document to PDF: `md2pdf input.md output.pdf`.

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "usage: md2pdf <input.md | directory> <output.pdf> [--typst <file>] [--no-source]"
        );
        std::process::exit(2);
    }
    let book = match mdxl_core::Book::open(Path::new(&args[1])) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    for w in &book.warnings {
        eprintln!("warning: {w}");
    }
    let mut options = mdxl_pdf::PdfOptions::default();
    let mut i = 3;
    while i < args.len() {
        match args[i].as_str() {
            "--typst" => {
                i += 1;
                options.debug_source = args.get(i).map(Into::into);
            }
            "--no-source" => options.embed_source = false,
            "--sheet-headings" => options.sheet_headings = true,
            other => eprintln!("ignoring {other}"),
        }
        i += 1;
    }
    let start = std::time::Instant::now();
    match mdxl_pdf::export_pdf_with_notes(&book, &options) {
        Ok(out) => {
            for n in &out.notes {
                eprintln!("note: {n}");
            }
            eprintln!(
                "{} page(s), {} bytes, {:.2}s",
                out.pages,
                out.pdf.len(),
                start.elapsed().as_secs_f64()
            );
            if let Err(e) = std::fs::write(&args[2], out.pdf) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
