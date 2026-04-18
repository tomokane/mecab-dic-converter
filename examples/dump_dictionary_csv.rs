use std::{
    env,
    io::{self, BufWriter},
    path::PathBuf,
    process,
};

use mecab_dic_converter::{DebugCsvResolver, DebugDictionaryCsvTarget};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let (root, target) = parse_args(&args);

    let resolver = DebugCsvResolver::open(&root)?;
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    resolver.write_dictionary_csv(&mut writer, target)?;
    Ok(())
}

fn parse_args(args: &[String]) -> (PathBuf, DebugDictionaryCsvTarget) {
    match args {
        [] => (default_root(), DebugDictionaryCsvTarget::Both),
        [single] => parse_target(single)
            .map(|target| (default_root(), target))
            .unwrap_or_else(|| (PathBuf::from(single), DebugDictionaryCsvTarget::Both)),
        [root, target] => {
            let Some(target) = parse_target(target) else {
                usage_and_exit();
            };
            (PathBuf::from(root), target)
        }
        _ => usage_and_exit(),
    }
}

fn parse_target(value: &str) -> Option<DebugDictionaryCsvTarget> {
    match value {
        "system" => Some(DebugDictionaryCsvTarget::System),
        "unknown" => Some(DebugDictionaryCsvTarget::Unknown),
        "both" => Some(DebugDictionaryCsvTarget::Both),
        _ => None,
    }
}

fn usage_and_exit() -> ! {
    eprintln!(
        "usage: cargo run --example dump_dictionary_csv -- [dictionary_root] [system|unknown|both]"
    );
    process::exit(2);
}

fn default_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("mecab-dicts")
        .join("unidic-novel-v202512")
}
