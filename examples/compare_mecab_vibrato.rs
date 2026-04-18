#[cfg(feature = "vibrato-export")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        collections::BTreeSet,
        env,
        ffi::OsString,
        fmt::Write as _,
        io::{self, Write},
        path::{Path, PathBuf},
        process::{Command, Stdio},
    };

    use mecab_dic_converter::{
        CharDefResolver, MatrixDefResolver, NormalWordDecoder, UnknownWordDecoder,
    };
    use vibrato_rkyv::{Tokenizer, dictionary::SystemDictionaryBuilder};

    #[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
    struct LexRow {
        surface: String,
        left_id: u16,
        right_id: u16,
        word_cost: i16,
        feature: String,
    }

    #[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
    struct UnkRow {
        category_name: String,
        left_id: u16,
        right_id: u16,
        word_cost: i16,
        feature: String,
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct TokenLine {
        surface: String,
        feature: String,
    }

    let mut args = env::args_os();
    let _ = args.next();

    let text = match args.next() {
        Some(text) => os_string_to_string(text)?,
        None => "京都東京都".to_owned(),
    };
    if text.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "text must not be empty").into());
    }

    let dictionary_root = args.next().map(PathBuf::from).unwrap_or_else(default_root);

    let mecab_tokens = analyze_with_mecab(&dictionary_root, &text)?;
    let vibrato_tokens = analyze_with_vibrato_subset(&dictionary_root, &text)?;

    println!("text: {text}");
    println!("dictionary_root: {}", dictionary_root.display());
    println!("match: {}", mecab_tokens == vibrato_tokens);
    println!();
    println!("[mecab]");
    print_token_lines(&mecab_tokens);
    println!();
    println!("[vibrato]");
    print_token_lines(&vibrato_tokens);

    if mecab_tokens == vibrato_tokens {
        return Ok(());
    }

    println!();
    println!("[diff]");
    let max_len = mecab_tokens.len().max(vibrato_tokens.len());
    for index in 0..max_len {
        let mecab = mecab_tokens.get(index);
        let vibrato = vibrato_tokens.get(index);
        if mecab == vibrato {
            continue;
        }

        println!("index {index}:");
        println!(
            "  mecab   : {}",
            format_token_line(mecab).unwrap_or_else(|| "<missing>".to_owned())
        );
        println!(
            "  vibrato : {}",
            format_token_line(vibrato).unwrap_or_else(|| "<missing>".to_owned())
        );
    }

    return Err(io::Error::other("mecab and vibrato outputs differ").into());

    fn analyze_with_mecab(
        dictionary_root: &Path,
        text: &str,
    ) -> Result<Vec<TokenLine>, Box<dyn std::error::Error>> {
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
        stdin.write_all(text.as_bytes())?;
        stdin.write_all(b"\n")?;
        drop(stdin);

        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(
                io::Error::other(format!("mecab exited with status {}", output.status)).into(),
            );
        }

        parse_mecab_output(&String::from_utf8(output.stdout)?)
    }

    fn analyze_with_vibrato_subset(
        dictionary_root: &Path,
        text: &str,
    ) -> Result<Vec<TokenLine>, Box<dyn std::error::Error>> {
        let normal_decoder = NormalWordDecoder::open(dictionary_root)?;
        let unknown_decoder = UnknownWordDecoder::open(dictionary_root)?;
        let char_def_resolver = CharDefResolver::open(dictionary_root)?;
        let matrix_resolver = MatrixDefResolver::open(dictionary_root)?;

        let system_dictionary = normal_decoder.system_dictionary()?;
        let unknown_dictionary = unknown_decoder.resources().unknown_dictionary()?;
        let matrix = matrix_resolver.matrix()?;

        let mut lex_rows = BTreeSet::new();
        let mut unk_rows = BTreeSet::new();
        let mut left_ids = BTreeSet::from([0u16]);
        let mut right_ids = BTreeSet::from([0u16]);

        for start in text.char_indices().map(|(index, _)| index) {
            let suffix = &text[start..];
            let normal_candidates = normal_decoder.lookup(suffix)?;
            for candidate in &normal_candidates {
                let surface_start = candidate.surface_byte_start();
                let surface_end = surface_start + candidate.byte_len();
                let surface = &suffix[surface_start..surface_end];
                for token in candidate.tokens() {
                    lex_rows.insert(LexRow {
                        surface: surface.to_owned(),
                        left_id: token.left_context_id(),
                        right_id: token.right_context_id(),
                        word_cost: token.word_cost(),
                        feature: system_dictionary.feature_for_token(token)?.to_owned(),
                    });
                    left_ids.insert(token.left_context_id());
                    right_ids.insert(token.right_context_id());
                }
            }

            let unknown_candidates =
                unknown_decoder.lookup_candidates(suffix, !normal_candidates.is_empty())?;
            for candidate in &unknown_candidates {
                for token in candidate.tokens() {
                    unk_rows.insert(UnkRow {
                        category_name: candidate.category_name().to_owned(),
                        left_id: token.left_context_id(),
                        right_id: token.right_context_id(),
                        word_cost: token.word_cost(),
                        feature: unknown_dictionary.feature_for_token(token)?.to_owned(),
                    });
                    left_ids.insert(token.left_context_id());
                    right_ids.insert(token.right_context_id());
                }
            }
        }

        let left_ids: Vec<_> = left_ids.into_iter().collect();
        let right_ids: Vec<_> = right_ids.into_iter().collect();

        let mut lex_csv = String::new();
        for row in &lex_rows {
            push_csv_row(
                &mut lex_csv,
                &row.surface,
                remap_id(row.left_id, &left_ids),
                remap_id(row.right_id, &right_ids),
                row.word_cost,
                &row.feature,
            );
        }

        let mut unk_def = String::new();
        for row in &unk_rows {
            push_csv_row(
                &mut unk_def,
                &row.category_name,
                remap_id(row.left_id, &left_ids),
                remap_id(row.right_id, &right_ids),
                row.word_cost,
                &row.feature,
            );
        }

        let mut char_def = Vec::new();
        char_def_resolver.write_char_def(&mut char_def)?;

        let mut matrix_def = String::new();
        writeln!(&mut matrix_def, "{} {}", right_ids.len(), left_ids.len())?;
        for (new_left_id, &old_left_id) in left_ids.iter().enumerate() {
            for (new_right_id, &old_right_id) in right_ids.iter().enumerate() {
                let cost =
                    matrix.transition_cost(usize::from(old_right_id), usize::from(old_left_id))?;
                if cost != 0 {
                    writeln!(&mut matrix_def, "{new_right_id} {new_left_id} {cost}")?;
                }
            }
        }

        let dictionary = SystemDictionaryBuilder::from_readers(
            lex_csv.as_bytes(),
            matrix_def.as_bytes(),
            char_def.as_slice(),
            unk_def.as_bytes(),
        )?;
        let tokenizer = Tokenizer::from_inner(dictionary)
            .ignore_space(true)?
            .max_grouping_len(unknown_decoder.max_grouping_size());
        let mut worker = tokenizer.new_worker();
        worker.reset_sentence(text);
        worker.tokenize();

        let mut tokens = Vec::with_capacity(worker.num_tokens());
        for index in 0..worker.num_tokens() {
            let token = worker.token(index);
            tokens.push(TokenLine {
                surface: token.surface().to_owned(),
                feature: token.feature().to_owned(),
            });
        }

        Ok(tokens)
    }

    fn parse_mecab_output(output: &str) -> Result<Vec<TokenLine>, Box<dyn std::error::Error>> {
        let mut tokens = Vec::new();
        for line in output.lines() {
            if line == "EOS" || line.is_empty() {
                continue;
            }

            let (surface, feature) = line.split_once('\t').ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected mecab output line: {line}"),
                )
            })?;
            tokens.push(TokenLine {
                surface: surface.to_owned(),
                feature: feature.to_owned(),
            });
        }
        Ok(tokens)
    }

    fn push_csv_row(
        output: &mut String,
        head_field: &str,
        left_id: usize,
        right_id: usize,
        word_cost: i16,
        feature: &str,
    ) {
        push_csv_field(output, head_field);
        let _ = writeln!(output, ",{left_id},{right_id},{word_cost},{feature}");
    }

    fn push_csv_field(output: &mut String, field: &str) {
        if field.contains(',') || field.contains('"') || field.contains('\n') {
            output.push('"');
            for character in field.chars() {
                if character == '"' {
                    output.push('"');
                }
                output.push(character);
            }
            output.push('"');
            return;
        }

        output.push_str(field);
    }

    fn remap_id(original: u16, ids: &[u16]) -> usize {
        ids.binary_search(&original)
            .expect("collected connection id should exist in the remap table")
    }

    fn print_token_lines(tokens: &[TokenLine]) {
        for token in tokens {
            println!("{}\t{}", token.surface, token.feature);
        }
    }

    fn format_token_line(token: Option<&TokenLine>) -> Option<String> {
        token.map(|token| format!("{}\t{}", token.surface, token.feature))
    }

    fn default_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
    }

    fn os_string_to_string(value: OsString) -> Result<String, Box<dyn std::error::Error>> {
        value.into_string().map_err(|value| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "argument is not valid UTF-8: {}",
                    PathBuf::from(value).display()
                ),
            )
            .into()
        })
    }
}

#[cfg(not(feature = "vibrato-export"))]
fn main() {
    eprintln!("compare_mecab_vibrato requires the `vibrato-export` feature");
    std::process::exit(1);
}
