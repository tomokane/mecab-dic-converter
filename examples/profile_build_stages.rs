#[cfg(feature = "vibrato-export")]
use std::io;

#[cfg(feature = "vibrato-export")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{env, path::PathBuf, time::Instant};

    use mecab_dic_converter::{CharDefResolver, CompileInputResolver, MatrixDefResolver};
    use vibrato_rkyv::dictionary::SystemDictionaryBuilder;

    let mut args = env::args_os().skip(1);
    let dictionary_root = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
    });
    let zstd_worker_count = args
        .next()
        .map(parse_worker_count)
        .transpose()?
        .unwrap_or_else(default_zstd_worker_count);

    let overall_start = Instant::now();
    let compile_inputs = CompileInputResolver::open(&dictionary_root)?;
    let char_def_resolver = CharDefResolver::open(&dictionary_root)?;
    let matrix_def_resolver = MatrixDefResolver::open(&dictionary_root)?;

    let lex_start = Instant::now();
    let mut lex_csv = Vec::new();
    compile_inputs.write_lex_csv(&mut lex_csv)?;
    let lex_elapsed = lex_start.elapsed();

    let char_start = Instant::now();
    let mut char_def = Vec::new();
    char_def_resolver.write_char_def(&mut char_def)?;
    let char_elapsed = char_start.elapsed();

    let unk_start = Instant::now();
    let mut unk_def = Vec::new();
    compile_inputs.write_unk_def(&mut unk_def)?;
    let unk_elapsed = unk_start.elapsed();

    let matrix_start = Instant::now();
    let matrix = matrix_def_resolver.matrix()?;
    let matrix_costs = copy_matrix_costs(matrix.clone());
    let matrix_elapsed = matrix_start.elapsed();

    let build_start = Instant::now();
    let dictionary = SystemDictionaryBuilder::from_readers_with_matrix_costs(
        lex_csv.as_slice(),
        matrix_costs,
        matrix.right_context_size(),
        matrix.left_context_size(),
        char_def.as_slice(),
        unk_def.as_slice(),
    )?;
    let build_elapsed = build_start.elapsed();

    let serialize_start = Instant::now();
    dictionary.write(io::sink())?;
    let serialize_elapsed = serialize_start.elapsed();

    let zstd_start = Instant::now();
    let mut encoder = zstd::Encoder::new(io::sink(), 19)?;
    encoder.multithread(zstd_worker_count)?;
    dictionary.write(&mut encoder)?;
    encoder.finish()?;
    let zstd_elapsed = zstd_start.elapsed();

    let overall_elapsed = overall_start.elapsed();

    println!("dictionary_root: {}", dictionary_root.display());
    println!("lex_csv_bytes: {}", lex_csv.len());
    println!("char_def_bytes: {}", char_def.len());
    println!("unk_def_bytes: {}", unk_def.len());
    println!("lex_csv: {}", format_duration(lex_elapsed));
    println!("char_def: {}", format_duration(char_elapsed));
    println!("unk_def: {}", format_duration(unk_elapsed));
    println!(
        "matrix_connector_from_bin: {}",
        format_duration(matrix_elapsed)
    );
    println!(
        "builder_from_matrix_costs: {}",
        format_duration(build_elapsed)
    );
    println!("serialize_to_sink: {}", format_duration(serialize_elapsed));
    println!(
        "serialize_zstd_to_sink_workers_{}: {}",
        zstd_worker_count,
        format_duration(zstd_elapsed)
    );
    println!(
        "reconstruct_total: {}",
        format_duration(lex_elapsed + char_elapsed + unk_elapsed)
    );
    println!("overall: {}", format_duration(overall_elapsed));

    Ok(())
}

#[cfg(feature = "vibrato-export")]
fn copy_matrix_costs(matrix: mecab_dic_converter::MatrixView<'_>) -> Vec<i16> {
    matrix.costs().iter().map(|cost| cost.get()).collect()
}

#[cfg(feature = "vibrato-export")]
fn format_duration(duration: std::time::Duration) -> String {
    format!("{:.3}s", duration.as_secs_f64())
}

#[cfg(feature = "vibrato-export")]
fn default_zstd_worker_count() -> u32 {
    std::thread::available_parallelism()
        .map(|parallelism| parallelism.get().min(4) as u32)
        .unwrap_or(1)
}

#[cfg(feature = "vibrato-export")]
fn parse_worker_count(value: std::ffi::OsString) -> Result<u32, Box<dyn std::error::Error>> {
    let value = value
        .into_string()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "worker count must be UTF-8"))?;
    let parsed: u32 = value.parse()?;
    Ok(parsed)
}

#[cfg(not(feature = "vibrato-export"))]
fn main() {
    eprintln!("profile_build_stages requires the `vibrato-export` feature");
    std::process::exit(1);
}
