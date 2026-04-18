#[cfg(feature = "vibrato-export")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        env,
        fs::{self, File},
        io::{self, BufRead, BufReader, Write},
        path::{Path, PathBuf},
        process::{Command, Stdio},
    };

    use mecab_dic_converter::{
        DEFAULT_MAX_GROUPING_SIZE, DICRC_FILE_NAME, DictionaryConfig, VibratoRkyvEncoder,
    };
    use vibrato_rkyv::{Dictionary, Tokenizer};

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct TokenLine {
        surface: String,
        feature: String,
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct SentenceTokens {
        line_number: usize,
        source: String,
        tokens: Vec<TokenLine>,
    }

    let mut args = env::args_os();
    let _ = args.next();

    let mecab_dictionary_root = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(default_dictionary_root);
    let vibrato_dictionary_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(default_vibrato_dictionary_path);
    let input_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(default_input_path);
    let line_limit = match args.next() {
        Some(value) => parse_line_limit(&value)?,
        None => 50,
    };

    let input_lines = read_first_lines(&input_path, line_limit)?;
    let input_text = join_lines_for_mecab(&input_lines);

    let mecab_sentences = analyze_with_mecab(&mecab_dictionary_root, &input_lines, &input_text)?;
    let (vibrato_sentences, vibrato_source) = analyze_with_vibrato(
        &mecab_dictionary_root,
        &vibrato_dictionary_path,
        &input_lines,
    )?;

    let output_stem = comparison_output_stem(&input_path, line_limit);
    let mecab_output_path = PathBuf::from(format!("target/{output_stem}.mecab.tsv"));
    let vibrato_output_path = PathBuf::from(format!("target/{output_stem}.vibrato.tsv"));
    write_sentence_outputs(&mecab_output_path, &mecab_sentences)?;
    write_sentence_outputs(&vibrato_output_path, &vibrato_sentences)?;

    let diff = compare_sentences(&mecab_sentences, &vibrato_sentences);
    let mecab_token_count: usize = mecab_sentences
        .iter()
        .map(|sentence| sentence.tokens.len())
        .sum();
    let vibrato_token_count: usize = vibrato_sentences
        .iter()
        .map(|sentence| sentence.tokens.len())
        .sum();

    println!("input: {}", input_path.display());
    println!("line_limit: {line_limit}");
    println!("mecab_dictionary_root: {}", mecab_dictionary_root.display());
    println!("vibrato_dictionary: {}", vibrato_dictionary_path.display());
    println!("vibrato_source: {vibrato_source}");
    println!("sentences: {}", input_lines.len());
    println!("mecab_tokens: {mecab_token_count}");
    println!("vibrato_tokens: {vibrato_token_count}");
    println!("mecab_output: {}", mecab_output_path.display());
    println!("vibrato_output: {}", vibrato_output_path.display());
    println!("match: {}", diff.is_none());

    if let Some(diff) = diff {
        println!();
        println!("first_mismatch_line: {}", diff.line_number);
        println!("source: {}", diff.source);
        println!("mecab_tokens_on_line: {}", diff.mecab_tokens.len());
        println!("vibrato_tokens_on_line: {}", diff.vibrato_tokens.len());
        println!("mismatch_index: {}", diff.first_token_mismatch_index);
        println!();
        println!("[mecab line]");
        print_token_lines(&diff.mecab_tokens);
        println!("EOS");
        println!();
        println!("[vibrato line]");
        print_token_lines(&diff.vibrato_tokens);
        println!("EOS");
        return Err(io::Error::other("mecab and vibrato outputs differ").into());
    }

    return Ok(());

    #[derive(Debug)]
    struct SentenceDiff {
        line_number: usize,
        source: String,
        mecab_tokens: Vec<TokenLine>,
        vibrato_tokens: Vec<TokenLine>,
        first_token_mismatch_index: usize,
    }

    fn analyze_with_mecab(
        dictionary_root: &Path,
        input_lines: &[String],
        input_text: &str,
    ) -> Result<Vec<SentenceTokens>, Box<dyn std::error::Error>> {
        let mut child = Command::new("mecab")
            .arg("-d")
            .arg(dictionary_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("failed to capture mecab stdin"))?;
        stdin.write_all(input_text.as_bytes())?;
        drop(stdin);

        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(
                io::Error::other(format!("mecab exited with status {}", output.status)).into(),
            );
        }

        parse_mecab_output(input_lines, &String::from_utf8(output.stdout)?)
    }

    fn analyze_with_vibrato(
        dictionary_root: &Path,
        vibrato_dictionary_path: &Path,
        input_lines: &[String],
    ) -> Result<(Vec<SentenceTokens>, String), Box<dyn std::error::Error>> {
        let max_grouping_len = load_max_grouping_len(dictionary_root)?;
        let (tokenizer, source_description) = if vibrato_dictionary_path.exists() {
            let compressed = fs::read(vibrato_dictionary_path)?;
            let raw_dictionary = zstd::decode_all(compressed.as_slice())?;
            let dictionary = Dictionary::read(raw_dictionary.as_slice())?;
            (
                Tokenizer::new(dictionary),
                format!("zstd file ({})", vibrato_dictionary_path.display()),
            )
        } else {
            let encoder = VibratoRkyvEncoder::open(dictionary_root)?;
            (
                Tokenizer::from_inner(encoder.build_dictionary_inner()?),
                format!("in-memory build from {}", dictionary_root.display()),
            )
        };
        let tokenizer = tokenizer
            .ignore_space(true)?
            .max_grouping_len(max_grouping_len);
        let mut worker = tokenizer.new_worker();

        let mut sentences = Vec::with_capacity(input_lines.len());
        for (index, line) in input_lines.iter().enumerate() {
            worker.reset_sentence(line);
            worker.tokenize();

            let mut tokens = Vec::with_capacity(worker.num_tokens());
            for token_index in 0..worker.num_tokens() {
                let token = worker.token(token_index);
                tokens.push(TokenLine {
                    surface: token.surface().to_owned(),
                    feature: token.feature().to_owned(),
                });
            }

            sentences.push(SentenceTokens {
                line_number: index + 1,
                source: line.clone(),
                tokens,
            });
        }

        Ok((sentences, source_description))
    }

    fn load_max_grouping_len(dictionary_root: &Path) -> Result<usize, Box<dyn std::error::Error>> {
        let config = DictionaryConfig::load(dictionary_root.join(DICRC_FILE_NAME))?;
        Ok(config
            .max_grouping_size()?
            .unwrap_or(DEFAULT_MAX_GROUPING_SIZE))
    }

    fn parse_mecab_output(
        input_lines: &[String],
        output: &str,
    ) -> Result<Vec<SentenceTokens>, Box<dyn std::error::Error>> {
        let mut sentences = Vec::with_capacity(input_lines.len());
        let mut current_tokens = Vec::new();
        let mut line_index = 0usize;

        for line in output.lines() {
            if line == "EOS" {
                let source = input_lines.get(line_index).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "mecab produced more EOS markers than input lines",
                    )
                })?;
                sentences.push(SentenceTokens {
                    line_number: line_index + 1,
                    source: source.clone(),
                    tokens: std::mem::take(&mut current_tokens),
                });
                line_index += 1;
                continue;
            }

            if line.is_empty() {
                continue;
            }

            let (surface, feature) = line.split_once('\t').ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected mecab output line: {line}"),
                )
            })?;
            current_tokens.push(TokenLine {
                surface: surface.to_owned(),
                feature: feature.to_owned(),
            });
        }

        if !current_tokens.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "mecab output ended without a final EOS",
            )
            .into());
        }

        if line_index != input_lines.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mecab EOS count mismatch: expected {}, got {}",
                    input_lines.len(),
                    line_index
                ),
            )
            .into());
        }

        Ok(sentences)
    }

    fn compare_sentences(
        mecab_sentences: &[SentenceTokens],
        vibrato_sentences: &[SentenceTokens],
    ) -> Option<SentenceDiff> {
        for (mecab, vibrato) in mecab_sentences.iter().zip(vibrato_sentences) {
            let mismatch_index = first_mismatch_index(&mecab.tokens, &vibrato.tokens);
            if mismatch_index.is_some() || mecab.tokens.len() != vibrato.tokens.len() {
                return Some(SentenceDiff {
                    line_number: mecab.line_number,
                    source: mecab.source.clone(),
                    mecab_tokens: mecab.tokens.clone(),
                    vibrato_tokens: vibrato.tokens.clone(),
                    first_token_mismatch_index: mismatch_index
                        .unwrap_or_else(|| mecab.tokens.len().min(vibrato.tokens.len())),
                });
            }
        }
        None
    }

    fn first_mismatch_index(left: &[TokenLine], right: &[TokenLine]) -> Option<usize> {
        for (index, (left_token, right_token)) in left.iter().zip(right).enumerate() {
            if left_token != right_token {
                return Some(index);
            }
        }
        None
    }

    fn write_sentence_outputs(
        output_path: &Path,
        sentences: &[SentenceTokens],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut output = File::create(output_path)?;
        for sentence in sentences {
            for token in &sentence.tokens {
                writeln!(output, "{}\t{}", token.surface, token.feature)?;
            }
            writeln!(output, "EOS")?;
        }
        Ok(())
    }

    fn print_token_lines(tokens: &[TokenLine]) {
        for token in tokens {
            println!("{}\t{}", token.surface, token.feature);
        }
    }

    fn read_first_lines(
        input_path: &Path,
        line_limit: usize,
    ) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let file = File::open(input_path)?;
        let reader = BufReader::new(file);
        let mut lines = Vec::with_capacity(line_limit);

        for line in reader.lines().take(line_limit) {
            lines.push(line?);
        }

        if lines.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "input has no lines").into());
        }

        Ok(lines)
    }

    fn join_lines_for_mecab(lines: &[String]) -> String {
        let mut output = String::new();
        for line in lines {
            output.push_str(line);
            output.push('\n');
        }
        output
    }

    fn comparison_output_stem(input_path: &Path, line_limit: usize) -> String {
        let stem = input_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("comparison");
        format!("{stem}_head{line_limit}")
    }

    fn parse_line_limit(value: &std::ffi::OsStr) -> Result<usize, Box<dyn std::error::Error>> {
        let value = value.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "line limit must be valid UTF-8",
            )
        })?;
        let line_limit = value.parse::<usize>()?;
        if line_limit == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "line limit must be greater than zero",
            )
            .into());
        }
        Ok(line_limit)
    }

    fn default_dictionary_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
    }

    fn default_vibrato_dictionary_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("system.dic.zst")
    }

    fn default_input_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("samples")
            .join("takekurabe.txt")
    }
}

#[cfg(not(feature = "vibrato-export"))]
fn main() {
    eprintln!("compare_mecab_vibrato_full requires the `vibrato-export` feature");
    std::process::exit(1);
}
