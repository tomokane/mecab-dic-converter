#[cfg(feature = "vibrato-export")]
use std::io::{self, IsTerminal, Write};

#[cfg(feature = "vibrato-export")]
use mecab_dic_converter::{
    VibratoRkyvEncodeProgress, VibratoRkyvEncodeProgressUnit, VibratoRkyvEncodeStage,
    VibratoRkyvEncoder,
};

#[cfg(feature = "vibrato-export")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        env,
        fs::{self, File},
        path::PathBuf,
    };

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
    let mut progress_printer = ProgressPrinter::new(io::stderr().is_terminal());

    match encoder.write_dictionary_zstd_with_progress(file, |progress| {
        let _ = progress_printer.print(progress);
    }) {
        Ok(()) => {
            let _ = progress_printer.finish();
            fs::rename(&temp_output_path, &output_path)?;
            eprintln!("wrote {}", output_path.display());
            Ok(())
        }
        Err(error) => {
            let _ = progress_printer.finish();
            let _ = fs::remove_file(&temp_output_path);
            Err(error.into())
        }
    }
}

#[cfg(feature = "vibrato-export")]
struct ProgressPrinter {
    interactive: bool,
    current_stage: Option<VibratoRkyvEncodeStage>,
    last_line_width: usize,
}

#[cfg(feature = "vibrato-export")]
impl ProgressPrinter {
    fn new(interactive: bool) -> Self {
        Self {
            interactive,
            current_stage: None,
            last_line_width: 0,
        }
    }

    fn print(&mut self, progress: VibratoRkyvEncodeProgress) -> io::Result<()> {
        let message = format_progress(progress);
        let mut stderr = io::stderr().lock();

        if self.interactive {
            if self.current_stage != Some(progress.stage()) {
                if self.current_stage.is_some() && self.last_line_width > 0 {
                    writeln!(stderr)?;
                    self.last_line_width = 0;
                }
                self.current_stage = Some(progress.stage());
            }

            let padding = self.last_line_width.saturating_sub(message.len());
            write!(stderr, "\r{message}{:padding$}", "", padding = padding)?;
            stderr.flush()?;
            self.last_line_width = message.len();

            if progress.stage() == VibratoRkyvEncodeStage::Finished {
                writeln!(stderr)?;
                self.current_stage = None;
                self.last_line_width = 0;
            }
        } else {
            writeln!(stderr, "{message}")?;
            self.current_stage = Some(progress.stage());
        }

        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        if self.interactive && self.last_line_width > 0 {
            let mut stderr = io::stderr().lock();
            writeln!(stderr)?;
            stderr.flush()?;
        }
        self.current_stage = None;
        self.last_line_width = 0;
        Ok(())
    }
}

#[cfg(feature = "vibrato-export")]
fn format_progress(progress: VibratoRkyvEncodeProgress) -> String {
    let stage = stage_label(progress.stage());
    let unit = unit_label(progress.unit());

    match progress.total() {
        Some(total) if total > 0 => format!(
            "{stage:<20} {:>6.2}% ({}/{total} {unit})",
            progress.fraction().unwrap_or(0.0) * 100.0,
            progress.completed(),
        ),
        _ => format!("{stage:<20} in progress"),
    }
}

#[cfg(feature = "vibrato-export")]
fn stage_label(stage: VibratoRkyvEncodeStage) -> &'static str {
    match stage {
        VibratoRkyvEncodeStage::ReconstructLexCsv => "reconstruct lex.csv",
        VibratoRkyvEncodeStage::ReconstructCharDef => "reconstruct char.def",
        VibratoRkyvEncodeStage::ReconstructUnkDef => "reconstruct unk.def",
        VibratoRkyvEncodeStage::BuildDictionary => "build dictionary",
        VibratoRkyvEncodeStage::BuildMatrixConnector => "build matrix connector",
        VibratoRkyvEncodeStage::SerializeDictionary => "serialize dictionary",
        VibratoRkyvEncodeStage::CompressDictionary => "compress dictionary",
        VibratoRkyvEncodeStage::Finished => "finished",
    }
}

#[cfg(feature = "vibrato-export")]
fn unit_label(unit: VibratoRkyvEncodeProgressUnit) -> &'static str {
    match unit {
        VibratoRkyvEncodeProgressUnit::Rows => "rows",
        VibratoRkyvEncodeProgressUnit::MatrixCells => "cells",
        VibratoRkyvEncodeProgressUnit::Bytes => "bytes",
        VibratoRkyvEncodeProgressUnit::Steps => "steps",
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
