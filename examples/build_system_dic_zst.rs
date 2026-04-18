#[cfg(feature = "vibrato-export")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        env,
        fs::{self, File},
        path::PathBuf,
    };

    use mecab_dic_converter::VibratoRkyvEncoder;

    let mut args = env::args_os();
    let _ = args.next();

    let dictionary_root = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
    });
    let output_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("system.dic.zst"));

    if cfg!(debug_assertions) {
        eprintln!(
            "building large dictionaries is much slower in debug builds; prefer `cargo run --release --example build_system_dic_zst --features vibrato-export`"
        );
    }

    let encoder = VibratoRkyvEncoder::open(&dictionary_root)?;
    let temp_output_path = temporary_output_path(&output_path);
    let file = File::create(&temp_output_path)?;

    match encoder.write_dictionary_zstd(file) {
        Ok(()) => {
            fs::rename(&temp_output_path, &output_path)?;
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(&temp_output_path);
            Err(error.into())
        }
    }
}

#[cfg(feature = "vibrato-export")]
fn temporary_output_path(output_path: &std::path::Path) -> std::path::PathBuf {
    let parent = output_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let file_name = output_path
        .file_name()
        .unwrap_or_else(|| output_path.as_os_str());
    let mut temp_name = file_name.to_os_string();
    temp_name.push(format!(".tmp.{}", std::process::id()));
    parent.join(temp_name)
}

#[cfg(not(feature = "vibrato-export"))]
fn main() {
    eprintln!("build_system_dic_zst requires the `vibrato-export` feature");
    std::process::exit(1);
}
