//! `office <docx|excel|pptx> <command> [args...]`
//! ponytail: each format keeps its own error type and zip helpers; share them
//! when they need to change together.

mod docx;
mod excel;
mod pptx;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().collect();
    let kind = if args.len() > 1 { args.remove(1) } else { String::new() };
    match kind.as_str() {
        "docx" => docx::main(args),
        "excel" => excel::main(args),
        "pptx" => pptx::main(args),
        _ => {
            eprintln!("usage: office <docx|excel|pptx> <command> [args...]");
            ExitCode::from(1)
        }
    }
}
