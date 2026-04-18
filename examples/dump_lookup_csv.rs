use std::{env, path::PathBuf, process};

use mecab_dic_converter::DebugCsvResolver;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    let (root, input) = match args.len() {
        1 => (default_root(), args.remove(0)),
        2 => (PathBuf::from(args.remove(0)), args.remove(0)),
        _ => {
            eprintln!("usage: cargo run --example dump_lookup_csv -- [dictionary_root] <input>");
            process::exit(2);
        }
    };

    let resolver = DebugCsvResolver::open(&root)?;
    print!("{}", resolver.render_lookup_csv(&input)?);
    Ok(())
}

fn default_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("mecab-dicts")
        .join("unidic-novel-v202512")
}
