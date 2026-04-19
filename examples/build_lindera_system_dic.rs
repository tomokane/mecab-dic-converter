#[cfg(feature = "lindera-export")]
use std::{env, path::PathBuf};

#[cfg(feature = "lindera-export")]
use mecab_dic_converter::LinderaEncoder;

#[cfg(feature = "lindera-export")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let program = env::args()
        .next()
        .unwrap_or_else(|| "build_lindera_system_dic".to_owned());
    let mut args = env::args_os().skip(1);
    let Some(root) = args.next().map(PathBuf::from) else {
        eprintln!("usage: {program} <compiled-mecab-dict-root> [output-dir]");
        eprintln!("note: Lindera 3.x cannot encode matrices whose context sizes exceed 32767");
        std::process::exit(2);
    };
    let output_dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/lindera-system-dic"));
    if args.next().is_some() {
        eprintln!("usage: {program} <compiled-mecab-dict-root> [output-dir]");
        std::process::exit(2);
    }

    let encoder = LinderaEncoder::open(&root)?;
    encoder.write_dictionary_dir_with_progress(&output_dir, |progress| {
        let total = progress.total().unwrap_or(progress.completed());
        eprintln!(
            "[{}/{}] {}",
            progress.completed(),
            total,
            stage_label(progress.stage()),
        );
    })?;

    eprintln!(
        "wrote Lindera dictionary directory to {}",
        output_dir.display()
    );
    Ok(())
}

#[cfg(not(feature = "lindera-export"))]
fn main() {
    eprintln!("build_lindera_system_dic requires --features lindera-export");
    std::process::exit(1);
}

#[cfg(feature = "lindera-export")]
fn stage_label(stage: mecab_dic_converter::LinderaEncodeStage) -> &'static str {
    match stage {
        mecab_dic_converter::LinderaEncodeStage::ReconstructLexCsv => "reconstruct lex.csv",
        mecab_dic_converter::LinderaEncodeStage::ReconstructCharDef => "reconstruct char.def",
        mecab_dic_converter::LinderaEncodeStage::ReconstructUnkDef => "reconstruct unk.def",
        mecab_dic_converter::LinderaEncodeStage::ReconstructMatrixDef => "reconstruct matrix.def",
        mecab_dic_converter::LinderaEncodeStage::BuildDictionary => {
            "build compiled Lindera directory"
        }
        mecab_dic_converter::LinderaEncodeStage::Finished => "finished",
    }
}
