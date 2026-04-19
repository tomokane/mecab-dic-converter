use std::{
    error::Error,
    io::{self, BufWriter},
    path::PathBuf,
    process::ExitCode,
};

use clap::{Args, Parser, Subcommand, ValueEnum};
use mecab_dic_converter::{
    CharDefResolver, DebugCsvResolver, DebugDictionaryCsvTarget, MatrixDefOutputMode,
    MatrixDefResolver,
};

#[cfg(feature = "lindera-export")]
use mecab_dic_converter::{LinderaEncodeProgressUnit, LinderaEncodeStage, LinderaEncoder};

#[cfg(feature = "vibrato-export")]
use mecab_dic_converter::{
    VibratoRkyvEncodeProgressUnit, VibratoRkyvEncodeStage, VibratoRkyvEncoder,
};

#[cfg(any(feature = "vibrato-export", feature = "lindera-export"))]
use std::io::{IsTerminal, Write};

#[cfg(feature = "vibrato-export")]
use std::{
    fs::{self, File},
    path::Path,
};

pub(crate) fn main() -> ExitCode {
    let cli = Cli::parse();

    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if is_broken_pipe(error.as_ref()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn Error>> {
    match cli.command {
        Command::Lookup(args) => run_lookup(args),
        Command::DumpDictionaryCsv(args) => run_dump_dictionary_csv(args),
        Command::DumpCharDef(args) => run_dump_char_def(args),
        Command::DumpMatrixDef(args) => run_dump_matrix_def(args),
        #[cfg(feature = "vibrato-export")]
        Command::BuildVibrato(args) => run_build_vibrato(args),
        #[cfg(feature = "lindera-export")]
        Command::BuildLindera(args) => run_build_lindera(args),
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "mecab-dic-converter",
    version,
    about = "Inspect compiled MeCab dictionaries and export them for downstream tokenizers"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Render lookup results as MeCab-like CSV.
    Lookup(LookupArgs),
    /// Dump reconstructed dictionary CSV rows.
    DumpDictionaryCsv(DumpDictionaryCsvArgs),
    /// Reconstruct char.def to stdout.
    DumpCharDef(DumpCharDefArgs),
    /// Reconstruct matrix.def to stdout.
    DumpMatrixDef(DumpMatrixDefArgs),
    #[cfg(feature = "vibrato-export")]
    /// Build a compressed Vibrato system dictionary.
    BuildVibrato(BuildVibratoArgs),
    #[cfg(feature = "lindera-export")]
    /// Build a compiled Lindera dictionary directory.
    BuildLindera(BuildLinderaArgs),
}

#[derive(Args, Debug)]
struct DictionaryRootArg {
    /// Path to a compiled MeCab dictionary root.
    #[arg(long, short = 'r', value_name = "PATH")]
    dictionary_root: PathBuf,
}

#[derive(Args, Debug)]
struct LookupArgs {
    #[command(flatten)]
    dictionary: DictionaryRootArg,
    /// Input text to look up.
    #[arg(value_name = "TEXT")]
    input: String,
}

#[derive(Args, Debug)]
struct DumpDictionaryCsvArgs {
    #[command(flatten)]
    dictionary: DictionaryRootArg,
    /// Which rows to emit.
    #[arg(long, value_enum, default_value_t = DictionaryCsvTargetArg::Both)]
    target: DictionaryCsvTargetArg,
}

#[derive(Args, Debug)]
struct DumpCharDefArgs {
    #[command(flatten)]
    dictionary: DictionaryRootArg,
}

#[derive(Args, Debug)]
struct DumpMatrixDefArgs {
    #[command(flatten)]
    dictionary: DictionaryRootArg,
    /// Whether to emit all matrix cells or only non-zero entries.
    #[arg(long, value_enum, default_value_t = MatrixModeArg::NonZero)]
    mode: MatrixModeArg,
}

#[cfg(feature = "vibrato-export")]
#[derive(Args, Debug)]
struct BuildVibratoArgs {
    #[command(flatten)]
    dictionary: DictionaryRootArg,
    /// Output .dic.zst file.
    #[arg(
        long,
        short = 'o',
        value_name = "PATH",
        default_value = "system.dic.zst"
    )]
    output: PathBuf,
}

#[cfg(feature = "lindera-export")]
#[derive(Args, Debug)]
struct BuildLinderaArgs {
    #[command(flatten)]
    dictionary: DictionaryRootArg,
    /// Output directory for compiled Lindera files.
    #[arg(
        long,
        short = 'o',
        value_name = "DIR",
        default_value = "target/lindera-system-dic"
    )]
    output_dir: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
enum DictionaryCsvTargetArg {
    System,
    Unknown,
    Both,
}

impl From<DictionaryCsvTargetArg> for DebugDictionaryCsvTarget {
    fn from(value: DictionaryCsvTargetArg) -> Self {
        match value {
            DictionaryCsvTargetArg::System => Self::System,
            DictionaryCsvTargetArg::Unknown => Self::Unknown,
            DictionaryCsvTargetArg::Both => Self::Both,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
enum MatrixModeArg {
    All,
    NonZero,
}

impl From<MatrixModeArg> for MatrixDefOutputMode {
    fn from(value: MatrixModeArg) -> Self {
        match value {
            MatrixModeArg::All => Self::All,
            MatrixModeArg::NonZero => Self::NonZero,
        }
    }
}

fn run_lookup(args: LookupArgs) -> Result<(), Box<dyn Error>> {
    let resolver = DebugCsvResolver::open(&args.dictionary.dictionary_root)?;
    print!("{}", resolver.render_lookup_csv(&args.input)?);
    Ok(())
}

fn run_dump_dictionary_csv(args: DumpDictionaryCsvArgs) -> Result<(), Box<dyn Error>> {
    let resolver = DebugCsvResolver::open(&args.dictionary.dictionary_root)?;
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    resolver.write_dictionary_csv(&mut writer, args.target.into())?;
    Ok(())
}

fn run_dump_char_def(args: DumpCharDefArgs) -> Result<(), Box<dyn Error>> {
    let resolver = CharDefResolver::open(&args.dictionary.dictionary_root)?;
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    resolver.write_char_def(&mut writer)?;
    Ok(())
}

fn run_dump_matrix_def(args: DumpMatrixDefArgs) -> Result<(), Box<dyn Error>> {
    let resolver = MatrixDefResolver::open(&args.dictionary.dictionary_root)?;
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    resolver.write_matrix_def(&mut writer, args.mode.into())?;
    Ok(())
}

#[cfg(feature = "vibrato-export")]
fn run_build_vibrato(args: BuildVibratoArgs) -> Result<(), Box<dyn Error>> {
    if cfg!(debug_assertions) {
        eprintln!("building large dictionaries is much slower in debug builds; prefer `--release`");
    }

    let encoder = VibratoRkyvEncoder::open(&args.dictionary.dictionary_root)?;
    let temp_output_path = temporary_output_path(&args.output);
    let file = File::create(&temp_output_path)?;
    let mut progress_printer = ProgressPrinter::new(io::stderr().is_terminal());

    match encoder.write_dictionary_zstd_with_progress(file, |progress| {
        let message = format_progress(
            vibrato_stage_label(progress.stage()),
            vibrato_unit_label(progress.unit()),
            progress.completed(),
            progress.total(),
        );
        let _ = progress_printer.print_message(
            vibrato_stage_label(progress.stage()),
            &message,
            progress.stage() == VibratoRkyvEncodeStage::Finished,
        );
    }) {
        Ok(()) => {
            let _ = progress_printer.finish();
            fs::rename(&temp_output_path, &args.output)?;
            eprintln!("wrote {}", args.output.display());
            Ok(())
        }
        Err(error) => {
            let _ = progress_printer.finish();
            let _ = fs::remove_file(&temp_output_path);
            Err(error.into())
        }
    }
}

#[cfg(feature = "lindera-export")]
fn run_build_lindera(args: BuildLinderaArgs) -> Result<(), Box<dyn Error>> {
    let encoder = LinderaEncoder::open(&args.dictionary.dictionary_root)?;
    let mut progress_printer = ProgressPrinter::new(io::stderr().is_terminal());

    encoder.write_dictionary_dir_with_progress(&args.output_dir, |progress| {
        let message = format_progress(
            lindera_stage_label(progress.stage()),
            lindera_unit_label(progress.unit()),
            progress.completed(),
            progress.total(),
        );
        let _ = progress_printer.print_message(
            lindera_stage_label(progress.stage()),
            &message,
            progress.stage() == LinderaEncodeStage::Finished,
        );
    })?;

    let _ = progress_printer.finish();
    eprintln!("wrote {}", args.output_dir.display());
    Ok(())
}

fn is_broken_pipe(error: &(dyn Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(source) = current {
        if let Some(io_error) = source.downcast_ref::<io::Error>() {
            if io_error.kind() == io::ErrorKind::BrokenPipe {
                return true;
            }
        }
        current = source.source();
    }
    false
}

#[cfg(feature = "vibrato-export")]
fn temporary_output_path(output_path: &Path) -> PathBuf {
    let parent = output_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = output_path
        .file_name()
        .unwrap_or_else(|| output_path.as_os_str());
    let mut temp_name = file_name.to_os_string();
    temp_name.push(format!(".tmp.{}", std::process::id()));
    parent.join(temp_name)
}

#[cfg(any(feature = "vibrato-export", feature = "lindera-export"))]
struct ProgressPrinter {
    interactive: bool,
    current_stage: Option<&'static str>,
    last_line_width: usize,
}

#[cfg(any(feature = "vibrato-export", feature = "lindera-export"))]
impl ProgressPrinter {
    fn new(interactive: bool) -> Self {
        Self {
            interactive,
            current_stage: None,
            last_line_width: 0,
        }
    }

    fn print_message(
        &mut self,
        stage: &'static str,
        message: &str,
        finished: bool,
    ) -> io::Result<()> {
        let mut stderr = io::stderr().lock();

        if self.interactive {
            if self.current_stage != Some(stage) {
                if self.current_stage.is_some() && self.last_line_width > 0 {
                    writeln!(stderr)?;
                    self.last_line_width = 0;
                }
                self.current_stage = Some(stage);
            }

            let padding = self.last_line_width.saturating_sub(message.len());
            write!(stderr, "\r{message}{:padding$}", "", padding = padding)?;
            stderr.flush()?;
            self.last_line_width = message.len();

            if finished {
                writeln!(stderr)?;
                self.current_stage = None;
                self.last_line_width = 0;
            }
        } else {
            writeln!(stderr, "{message}")?;
            if finished {
                self.current_stage = None;
                self.last_line_width = 0;
            } else {
                self.current_stage = Some(stage);
            }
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

#[cfg(any(feature = "vibrato-export", feature = "lindera-export"))]
fn format_progress(
    stage: &'static str,
    unit: &'static str,
    completed: u64,
    total: Option<u64>,
) -> String {
    match total {
        Some(total) if total > 0 => format!(
            "{stage:<24} {:>6.2}% ({completed}/{total} {unit})",
            completed as f64 / total as f64 * 100.0,
        ),
        _ => format!("{stage:<24} in progress"),
    }
}

#[cfg(feature = "vibrato-export")]
fn vibrato_stage_label(stage: VibratoRkyvEncodeStage) -> &'static str {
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
fn vibrato_unit_label(unit: VibratoRkyvEncodeProgressUnit) -> &'static str {
    match unit {
        VibratoRkyvEncodeProgressUnit::Rows => "rows",
        VibratoRkyvEncodeProgressUnit::MatrixCells => "cells",
        VibratoRkyvEncodeProgressUnit::Bytes => "bytes",
        VibratoRkyvEncodeProgressUnit::Steps => "steps",
    }
}

#[cfg(feature = "lindera-export")]
fn lindera_stage_label(stage: LinderaEncodeStage) -> &'static str {
    match stage {
        LinderaEncodeStage::ReconstructLexCsv => "reconstruct lex.csv",
        LinderaEncodeStage::ReconstructCharDef => "reconstruct char.def",
        LinderaEncodeStage::ReconstructUnkDef => "reconstruct unk.def",
        LinderaEncodeStage::ReconstructMatrixDef => "reconstruct matrix.def",
        LinderaEncodeStage::BuildDictionary => "build Lindera directory",
        LinderaEncodeStage::Finished => "finished",
    }
}

#[cfg(feature = "lindera-export")]
fn lindera_unit_label(unit: LinderaEncodeProgressUnit) -> &'static str {
    match unit {
        LinderaEncodeProgressUnit::Rows => "rows",
        LinderaEncodeProgressUnit::Steps => "steps",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lookup_subcommand() {
        let cli = Cli::try_parse_from([
            "mecab-dic-converter",
            "lookup",
            "--dictionary-root",
            "dict",
            "京都",
        ])
        .expect("lookup args should parse");

        match cli.command {
            Command::Lookup(args) => {
                assert_eq!(args.dictionary.dictionary_root, PathBuf::from("dict"));
                assert_eq!(args.input, "京都");
            }
            command => panic!("unexpected command: {command:?}"),
        }
    }

    #[test]
    fn parses_dump_matrix_def_mode() {
        let cli = Cli::try_parse_from([
            "mecab-dic-converter",
            "dump-matrix-def",
            "--dictionary-root",
            "dict",
            "--mode",
            "all",
        ])
        .expect("dump-matrix-def args should parse");

        match cli.command {
            Command::DumpMatrixDef(args) => {
                assert_eq!(args.dictionary.dictionary_root, PathBuf::from("dict"));
                assert_eq!(args.mode, MatrixModeArg::All);
            }
            command => panic!("unexpected command: {command:?}"),
        }
    }

    #[cfg(feature = "vibrato-export")]
    #[test]
    fn parses_build_vibrato_output() {
        let cli = Cli::try_parse_from([
            "mecab-dic-converter",
            "build-vibrato",
            "--dictionary-root",
            "dict",
            "--output",
            "system.dic.zst",
        ])
        .expect("build-vibrato args should parse");

        match cli.command {
            Command::BuildVibrato(args) => {
                assert_eq!(args.dictionary.dictionary_root, PathBuf::from("dict"));
                assert_eq!(args.output, PathBuf::from("system.dic.zst"));
            }
            command => panic!("unexpected command: {command:?}"),
        }
    }
}
