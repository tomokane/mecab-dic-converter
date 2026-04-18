use std::{
    env,
    io::{self, BufWriter},
    path::PathBuf,
    process,
};

use mecab_dic_converter::{MatrixDefExportError, MatrixDefOutputMode, MatrixDefResolver};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Err(error) = run() {
        if let Some(io_error) = error.downcast_ref::<io::Error>() {
            if io_error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
        }
        if let Some(MatrixDefExportError::Io { source }) =
            error.downcast_ref::<MatrixDefExportError>()
        {
            if source.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
        }
        return Err(error);
    }

    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let (root, mode) = parse_args(&args);

    let resolver = MatrixDefResolver::open(&root)?;
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    resolver.write_matrix_def(&mut writer, mode)?;
    Ok(())
}

fn parse_args(args: &[String]) -> (PathBuf, MatrixDefOutputMode) {
    match args {
        [] => (default_root(), MatrixDefOutputMode::NonZero),
        [single] => parse_mode(single)
            .map(|mode| (default_root(), mode))
            .unwrap_or_else(|| (PathBuf::from(single), MatrixDefOutputMode::NonZero)),
        [root, mode] => {
            let Some(mode) = parse_mode(mode) else {
                usage_and_exit();
            };
            (PathBuf::from(root), mode)
        }
        _ => usage_and_exit(),
    }
}

fn parse_mode(value: &str) -> Option<MatrixDefOutputMode> {
    match value {
        "all" => Some(MatrixDefOutputMode::All),
        "nonzero" => Some(MatrixDefOutputMode::NonZero),
        _ => None,
    }
}

fn usage_and_exit() -> ! {
    eprintln!(
        "usage: cargo run --example dump_matrix_def -- [dictionary_root] [all|nonzero]"
    );
    process::exit(2);
}

fn default_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("mecab-dicts")
        .join("unidic-novel-v202512")
}