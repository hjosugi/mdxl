use std::{env, fs};

fn main() -> Result<(), String> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [input, output] = args.as_slice() else {
        return Err("usage: probe INPUT.typ OUTPUT.pdf".into());
    };
    let source = fs::read_to_string(input).map_err(|error| error.to_string())?;
    fs::write(output, mdxl_pdf::compile_typst(&source, &[])?).map_err(|error| error.to_string())
}
