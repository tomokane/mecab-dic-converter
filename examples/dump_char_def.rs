use std::{
    env,
    io::{self, BufWriter},
    path::PathBuf,
};

use mecab_dic_converter::CharDefResolver;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(default_root);

    let resolver = CharDefResolver::open(&root)?;
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    resolver.write_char_def(&mut writer)?;
    Ok(())
}

fn default_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("mecab-dicts")
        .join("unidic-novel-v202512")
}
