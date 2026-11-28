//! `mdxl`: convert, format and inspect mdxl documents from the command line.

mod assist;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mdxl_core::Book;

const USAGE: &str = "\
mdxl — Markdown で保存する表計算ソフトのコマンドライン

使い方:
  mdxl convert <入力> <出力> [--standard|--compact]
      拡張子で形式を判断します: .md / .xlsx / .pdf / .html / 拡張子なし(ディレクトリ)
      --compact   方眼紙の空白列・結合セルを畳んだ標準 Markdown を出力
      --standard  出力 .md を標準 Markdown にする（数式は値、mdxl コメントなし）
  mdxl assist <入力> <出力.md> --range A1:B4 --model NAME [--sheet NAME] [--endpoint URL] [--hint 指示] [--ocr PAGE:X,Y,W,H] [--lang jpn]
      指定範囲だけをモデルで補助変換し、途中結果を出力に保存します
  mdxl fmt <ファイル|ディレクトリ>... [--check]
      正規形に整形します。--check は変更が必要なら終了コード 1
  mdxl check <ファイル>...
      読み込み時の警告を表示します（警告があれば終了コード 1）
  mdxl split <文書.md> <ディレクトリ>
      改ページごとに 1.md, 2.md, ... へ分割します
  mdxl join <ディレクトリ> <文書.md>
      1.md, 2.md, ... を 1 つのファイルにまとめます
  mdxl get <ファイル> <セル>...
      セルの表示値を出力します（例: 売上!D5）
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    let result = match cmd.as_str() {
        "assist" => assist::run(rest),
        "convert" => convert(rest),
        "fmt" => fmt(rest),
        "check" => check(rest),
        "split" => split(rest),
        "join" => join(rest),
        "get" => get(rest),
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            Ok(true)
        }
        "-V" | "--version" => {
            println!("mdxl {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        other => Err(format!("不明なコマンド: {other}\n\n{USAGE}")),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("mdxl: {e}");
            ExitCode::from(2)
        }
    }
}

fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn read(path: &Path) -> Result<Book, String> {
    if path.is_dir() {
        return Book::open(path);
    }
    match ext(path).as_str() {
        "md" | "markdown" | "txt" => Book::open(path),
        "xlsx" | "xlsm" => import_xlsx(path),
        "pdf" => import_pdf(path),
        other => Err(format!("{}: 読めない形式です (.{other})", path.display())),
    }
}

#[cfg(feature = "xlsx")]
fn import_xlsx(path: &Path) -> Result<Book, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (book, notes) = mdxl_xlsx::import_xlsx_with_report(&bytes)?;
    for n in notes {
        eprintln!("注意: {n}");
    }
    Ok(book)
}

#[cfg(not(feature = "xlsx"))]
fn import_xlsx(_path: &Path) -> Result<Book, String> {
    Err("この mdxl は xlsx 対応なしでビルドされています".into())
}

#[cfg(feature = "pdf")]
fn import_pdf(path: &Path) -> Result<Book, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    mdxl_pdf::import_pdf(&bytes)
}

#[cfg(not(feature = "pdf"))]
fn import_pdf(_path: &Path) -> Result<Book, String> {
    Err("この mdxl は PDF 対応なしでビルドされています".into())
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes the pictures a document refers to next to an output file.
fn write_assets(book: &Book, out: &Path) -> Result<(), String> {
    let root = out.parent().map(Path::to_path_buf).unwrap_or_default();
    book.write_assets_in(&root)
}

fn convert(args: &[String]) -> Result<bool, String> {
    let compact = args.iter().any(|a| a == "--compact");
    let standard = compact || args.iter().any(|a| a == "--standard");
    let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [input, output] = paths.as_slice() else {
        return Err("convert <入力> <出力>".into());
    };
    let (input, output) = (PathBuf::from(input), PathBuf::from(output));
    let mut book = read(&input)?;
    for w in &book.warnings {
        eprintln!("注意: {w}");
    }
    match ext(&output).as_str() {
        "md" | "markdown" if standard => {
            write_bytes(
                &output,
                if compact {
                    mdxl_core::stdmd::to_compact_markdown(&book)
                } else {
                    mdxl_core::stdmd::to_standard_markdown(&book)
                }
                .as_bytes(),
            )?;
            write_assets(&book, &output)?;
        }
        "md" | "markdown" => book.save(&output)?,
        "html" | "htm" => {
            let html =
                mdxl_core::html::document_html(&book, &mdxl_core::html::HtmlOptions::default());
            write_bytes(&output, html.as_bytes())?;
        }
        "xlsx" => write_bytes(&output, &export_xlsx(&book)?)?,
        "pdf" => write_bytes(&output, &export_pdf(&book)?)?,
        "" => {
            if book.doc().parts.len() == 1 {
                book.split_pages()?;
            }
            book.save(&output)?;
        }
        other => {
            return Err(format!(
                "{}: 書き出せない形式です (.{other})",
                output.display()
            ));
        }
    }
    eprintln!("{} → {}", input.display(), output.display());
    Ok(true)
}

#[cfg(feature = "xlsx")]
fn export_xlsx(book: &Book) -> Result<Vec<u8>, String> {
    let (bytes, notes) = mdxl_xlsx::export_xlsx_with_report(book)?;
    for n in notes {
        eprintln!("注意: {n}");
    }
    Ok(bytes)
}

#[cfg(not(feature = "xlsx"))]
fn export_xlsx(_book: &Book) -> Result<Vec<u8>, String> {
    Err("この mdxl は xlsx 対応なしでビルドされています".into())
}

#[cfg(feature = "pdf")]
fn export_pdf(book: &Book) -> Result<Vec<u8>, String> {
    let exported = mdxl_pdf::export_pdf_with_notes(book, &mdxl_pdf::PdfOptions::default())?;
    for note in exported.notes {
        eprintln!("注意: {note}");
    }
    Ok(exported.pdf)
}

#[cfg(not(feature = "pdf"))]
fn export_pdf(_book: &Book) -> Result<Vec<u8>, String> {
    Err("この mdxl は PDF 対応なしでビルドされています".into())
}

fn md_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_dir() {
        mdxl_core::fs::part_files(path)
    } else {
        Ok(vec![path.to_path_buf()])
    }
}

fn fmt(args: &[String]) -> Result<bool, String> {
    let check_only = args.iter().any(|a| a == "--check");
    let targets: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if targets.is_empty() {
        return Err("fmt <ファイル|ディレクトリ>...".into());
    }
    let mut clean = true;
    for t in targets {
        let path = PathBuf::from(t);
        let before: Vec<(PathBuf, String)> = md_files(&path)?
            .into_iter()
            .map(|p| {
                std::fs::read_to_string(&p)
                    .map(|s| (p.clone(), s))
                    .map_err(|e| format!("{}: {e}", p.display()))
            })
            .collect::<Result<_, _>>()?;
        let book = Book::open(&path)?;
        let after = book.to_parts();
        let changed: Vec<&PathBuf> = before
            .iter()
            .zip(after.iter().map(|(_, t)| t))
            .filter(|((_, old), new)| old != *new)
            .map(|((p, _), _)| p)
            .collect();
        if changed.is_empty() && before.len() == after.len() {
            continue;
        }
        clean = false;
        if check_only {
            for p in &changed {
                println!("{}", p.display());
            }
        } else if path.is_dir() {
            book.save(&path)?;
        } else {
            write_bytes(&path, book.to_markdown().as_bytes())?;
        }
    }
    Ok(clean || !check_only)
}

fn check(args: &[String]) -> Result<bool, String> {
    if args.is_empty() {
        return Err("check <ファイル>...".into());
    }
    let mut ok = true;
    for a in args {
        let book = read(Path::new(a))?;
        if book.warnings.is_empty() {
            println!("{a}: OK（{} シート）", book.sheet_count());
        } else {
            ok = false;
            for w in &book.warnings {
                println!("{a}: {w}");
            }
        }
    }
    Ok(ok)
}

fn split(args: &[String]) -> Result<bool, String> {
    let [input, dir] = args else {
        return Err("split <文書.md> <ディレクトリ>".into());
    };
    let mut book = Book::open(Path::new(input))?;
    book.split_pages()?;
    book.save(Path::new(dir))?;
    eprintln!("{} 個のファイルに分割しました", book.doc().parts.len());
    Ok(true)
}

fn join(args: &[String]) -> Result<bool, String> {
    let [dir, output] = args else {
        return Err("join <ディレクトリ> <文書.md>".into());
    };
    let mut book = Book::open(Path::new(dir))?;
    book.join_pages()?;
    book.save(Path::new(output))?;
    Ok(true)
}

fn get(args: &[String]) -> Result<bool, String> {
    let Some((file, cells)) = args.split_first() else {
        return Err("get <ファイル> <セル>...".into());
    };
    let book = read(Path::new(file))?;
    for c in cells {
        let (sheet, rest) = mdxl_core::refs::split_sheet_ref(c);
        let si = match sheet {
            Some(name) => book
                .sheet_index_by_name(&name)
                .ok_or_else(|| format!("シート「{name}」がありません"))?,
            None => 0,
        };
        let (r, col) = mdxl_core::refs::parse_cell(rest)
            .ok_or_else(|| format!("「{c}」はセル番地ではありません"))?;
        println!("{}", book.display(si, r, col));
    }
    Ok(true)
}
