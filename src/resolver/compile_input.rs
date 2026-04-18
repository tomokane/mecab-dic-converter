use std::{
    fmt::Write as _,
    io::{self, Write},
    path::Path,
    str,
};

use thiserror::Error;

use crate::decoder::darts::{DartsSearchError, RawDartsUnit};
use crate::decoder::dic::{DictionaryParseError, DictionaryTrieValue, DictionaryView, RawToken};
use crate::decoder::normal::{NormalWordDecodeError, NormalWordDecoder};
use crate::decoder::resource::DictionaryResourceError;
use crate::decoder::unknown::{UnknownWordDecodeError, UnknownWordDecoder};

const MIN_PROGRESS_UPDATE_ROWS: usize = 1;

/// Errors raised while reconstructing `lex.csv` and `unk.def` from compiled artifacts.
#[derive(Debug, Error)]
pub enum CompileInputExportError {
    #[error(transparent)]
    Normal(#[from] NormalWordDecodeError),
    #[error(transparent)]
    Unknown(#[from] UnknownWordDecodeError),
    #[error(transparent)]
    Resource(#[from] DictionaryResourceError),
    #[error(transparent)]
    Dictionary(#[from] DictionaryParseError),
    #[error(transparent)]
    Darts(#[from] DartsSearchError),
    #[error("reconstructed trie key is not valid UTF-8: {source}")]
    InvalidTrieKeyUtf8 {
        #[source]
        source: str::Utf8Error,
    },
    #[error("failed to write compile input output: {source}")]
    Io {
        #[source]
        source: io::Error,
    },
}

/// Resolver that reconstructs MeCab-compatible compile inputs for Vibrato.
#[derive(Debug)]
pub struct CompileInputResolver {
    normal_decoder: NormalWordDecoder,
    unknown_decoder: UnknownWordDecoder,
}

impl CompileInputResolver {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, CompileInputExportError> {
        Ok(Self {
            normal_decoder: NormalWordDecoder::open(root.as_ref())?,
            unknown_decoder: UnknownWordDecoder::open(root)?,
        })
    }

    pub fn normal_decoder(&self) -> &NormalWordDecoder {
        &self.normal_decoder
    }

    pub fn unknown_decoder(&self) -> &UnknownWordDecoder {
        &self.unknown_decoder
    }

    /// Streams reconstructed `lex.csv` rows in MeCab/Vibrato source format.
    pub fn write_lex_csv<W: Write>(&self, writer: &mut W) -> Result<(), CompileInputExportError> {
        self.write_lex_csv_with_limit(writer, None)
    }

    /// Streams reconstructed `unk.def` rows in MeCab/Vibrato source format.
    pub fn write_unk_def<W: Write>(&self, writer: &mut W) -> Result<(), CompileInputExportError> {
        self.write_unk_def_with_limit(writer, None)
    }

    pub(crate) fn write_lex_csv_with_progress<W>(
        &self,
        writer: &mut W,
        progress: &mut impl FnMut(usize, usize),
    ) -> Result<(), CompileInputExportError>
    where
        W: Write,
    {
        self.write_lex_csv_with_limit_and_progress(writer, None, progress)
    }

    pub(crate) fn write_unk_def_with_progress<W>(
        &self,
        writer: &mut W,
        progress: &mut impl FnMut(usize, usize),
    ) -> Result<(), CompileInputExportError>
    where
        W: Write,
    {
        self.write_unk_def_with_limit_and_progress(writer, None, progress)
    }

    fn write_lex_csv_with_limit<W: Write>(
        &self,
        writer: &mut W,
        limit: Option<usize>,
    ) -> Result<(), CompileInputExportError> {
        let mut noop_progress = |_: usize, _: usize| {};
        self.write_lex_csv_with_limit_and_progress(writer, limit, &mut noop_progress)
    }

    fn write_lex_csv_with_limit_and_progress<W, P>(
        &self,
        writer: &mut W,
        limit: Option<usize>,
        progress: &mut P,
    ) -> Result<(), CompileInputExportError>
    where
        W: Write,
        P: FnMut(usize, usize),
    {
        let dictionary = self.normal_decoder.system_dictionary()?;
        let mut remaining = limit;
        let mut row_buffer = String::with_capacity(256);
        let total_rows = limit
            .map(|row_limit| dictionary.tokens().len().min(row_limit))
            .unwrap_or_else(|| dictionary.tokens().len());
        let report_interval = progress_report_interval(total_rows);
        let mut completed_rows = 0usize;

        progress(0, total_rows);

        visit_dictionary_entries(&dictionary, |surface, _trie_value, tokens| {
            for token in tokens {
                if remaining.is_some_and(|count| count == 0) {
                    return Ok(());
                }

                write_mecab_csv_row(
                    writer,
                    &mut row_buffer,
                    surface,
                    token,
                    dictionary.feature_for_token(token)?,
                )?;
                completed_rows += 1;
                report_progress_if_needed(
                    progress,
                    completed_rows,
                    total_rows,
                    report_interval,
                );

                if let Some(count) = remaining.as_mut() {
                    *count = count.saturating_sub(1);
                }
            }

            Ok(())
        })
    }

    fn write_unk_def_with_limit<W: Write>(
        &self,
        writer: &mut W,
        limit: Option<usize>,
    ) -> Result<(), CompileInputExportError> {
        let mut noop_progress = |_: usize, _: usize| {};
        self.write_unk_def_with_limit_and_progress(writer, limit, &mut noop_progress)
    }

    fn write_unk_def_with_limit_and_progress<W, P>(
        &self,
        writer: &mut W,
        limit: Option<usize>,
        progress: &mut P,
    ) -> Result<(), CompileInputExportError>
    where
        W: Write,
        P: FnMut(usize, usize),
    {
        let dictionary = self.unknown_decoder.resources().unknown_dictionary()?;
        let mut remaining = limit;
        let mut row_buffer = String::with_capacity(256);
        let total_rows = total_unknown_rows(&self.unknown_decoder, &dictionary, limit)?;
        let report_interval = progress_report_interval(total_rows);
        let mut completed_rows = 0usize;

        progress(0, total_rows);

        for mapping in self.unknown_decoder.category_mappings() {
            let tokens = dictionary.tokens_for_decoded_trie_value(mapping.trie_value())?;
            for token in tokens {
                if remaining.is_some_and(|count| count == 0) {
                    return Ok(());
                }

                write_mecab_csv_row(
                    writer,
                    &mut row_buffer,
                    mapping.category_name(),
                    token,
                    dictionary.feature_for_token(token)?,
                )?;
                completed_rows += 1;
                report_progress_if_needed(
                    progress,
                    completed_rows,
                    total_rows,
                    report_interval,
                );

                if let Some(count) = remaining.as_mut() {
                    *count = count.saturating_sub(1);
                }
            }
        }

        Ok(())
    }
}

fn total_unknown_rows(
    unknown_decoder: &UnknownWordDecoder,
    dictionary: &DictionaryView<'_>,
    limit: Option<usize>,
) -> Result<usize, CompileInputExportError> {
    let mut total_rows = 0usize;
    for mapping in unknown_decoder.category_mappings() {
        total_rows += dictionary
            .tokens_for_decoded_trie_value(mapping.trie_value())?
            .len();
        if limit.is_some_and(|row_limit| total_rows >= row_limit) {
            return Ok(limit.unwrap_or(total_rows));
        }
    }

    Ok(limit.map(|row_limit| total_rows.min(row_limit)).unwrap_or(total_rows))
}

fn progress_report_interval(total_rows: usize) -> usize {
    (total_rows / 100).max(MIN_PROGRESS_UPDATE_ROWS)
}

fn report_progress<P>(
    progress: &mut P,
    completed_rows: usize,
    total_rows: usize,
) where
    P: FnMut(usize, usize),
{
    progress(completed_rows, total_rows);
}

fn report_progress_if_needed<P>(
    progress: &mut P,
    completed_rows: usize,
    total_rows: usize,
    report_interval: usize,
) where
    P: FnMut(usize, usize),
{
    if completed_rows == total_rows
        || completed_rows % report_interval == 0
        || completed_rows == MIN_PROGRESS_UPDATE_ROWS
    {
        report_progress(progress, completed_rows, total_rows);
    }
}

fn write_mecab_csv_row<W: Write>(
    writer: &mut W,
    row_buffer: &mut String,
    head_field: &str,
    token: &RawToken,
    feature: &str,
) -> Result<(), CompileInputExportError> {
    row_buffer.clear();
    write_csv_field_string(row_buffer, head_field);
    let _ = writeln!(
        row_buffer,
        ",{},{},{},{}",
        token.left_context_id(),
        token.right_context_id(),
        token.word_cost(),
        feature,
    );
    writer
        .write_all(row_buffer.as_bytes())
        .map_err(|source| CompileInputExportError::Io { source })
}

fn write_csv_field_string(output: &mut String, field: &str) {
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

#[derive(Debug)]
struct DartsTransitionIndex {
    offsets: Vec<usize>,
    child_indices: Vec<u32>,
}

impl DartsTransitionIndex {
    fn build(units: &[RawDartsUnit]) -> Self {
        let mut counts = vec![0_usize; units.len()];
        for (index, unit) in units.iter().enumerate().skip(1) {
            let parent = unit.check() as usize;
            if is_transition_child(parent, index, units.len()) {
                counts[parent] += 1;
            }
        }

        let mut offsets = vec![0_usize; units.len() + 1];
        for index in 0..units.len() {
            offsets[index + 1] = offsets[index] + counts[index];
        }

        let mut child_indices = vec![0_u32; offsets[units.len()]];
        let mut next_offsets = offsets[..units.len()].to_vec();
        for (index, unit) in units.iter().enumerate().skip(1) {
            let parent = unit.check() as usize;
            if is_transition_child(parent, index, units.len()) {
                let slot = next_offsets[parent];
                child_indices[slot] = index as u32;
                next_offsets[parent] += 1;
            }
        }

        Self {
            offsets,
            child_indices,
        }
    }

    fn children(&self, parent: usize) -> &[u32] {
        let start = self.offsets[parent];
        let end = self.offsets[parent + 1];
        &self.child_indices[start..end]
    }
}

fn is_transition_child(parent: usize, index: usize, unit_count: usize) -> bool {
    parent < unit_count && index > parent && index - parent <= 256
}

fn visit_dictionary_entries(
    dictionary: &DictionaryView<'_>,
    mut visitor: impl FnMut(
        &str,
        DictionaryTrieValue,
        &[RawToken],
    ) -> Result<(), CompileInputExportError>,
) -> Result<(), CompileInputExportError> {
    let trie = dictionary.trie();
    let units = trie.units();
    if units.is_empty() {
        return Ok(());
    }

    let transitions = DartsTransitionIndex::build(units);
    let root_base = darts_base_index(units[0].base())?;
    let mut key = Vec::new();
    visit_dictionary_node(
        dictionary,
        units,
        &transitions,
        root_base,
        &mut key,
        &mut visitor,
    )
}

fn visit_dictionary_node(
    dictionary: &DictionaryView<'_>,
    units: &[RawDartsUnit],
    transitions: &DartsTransitionIndex,
    base_index: usize,
    key: &mut Vec<u8>,
    visitor: &mut impl FnMut(
        &str,
        DictionaryTrieValue,
        &[RawToken],
    ) -> Result<(), CompileInputExportError>,
) -> Result<(), CompileInputExportError> {
    if let Some(raw_value) = terminal_trie_value(units, base_index) {
        let trie_value = dictionary.decode_trie_value(raw_value)?;
        let tokens = dictionary.tokens_for_decoded_trie_value(trie_value)?;
        let surface = str::from_utf8(key)
            .map_err(|source| CompileInputExportError::InvalidTrieKeyUtf8 { source })?;
        visitor(surface, trie_value, tokens)?;
    }

    for &child_index in transitions.children(base_index) {
        let child_index = child_index as usize;
        let label = (child_index - base_index - 1) as u8;
        key.push(label);
        let child_base = darts_base_index(units[child_index].base())?;
        visit_dictionary_node(dictionary, units, transitions, child_base, key, visitor)?;
        key.pop();
    }

    Ok(())
}

fn terminal_trie_value(units: &[RawDartsUnit], base_index: usize) -> Option<u32> {
    let unit = units.get(base_index)?;
    if unit.check() == base_index as u32 && unit.base() < 0 {
        return Some((-unit.base() - 1) as u32);
    }

    None
}

fn darts_base_index(base: i32) -> Result<usize, DartsSearchError> {
    usize::try_from(base).map_err(|_| DartsSearchError::InvalidBaseValue { base })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_checked_in_lex_csv_rows_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let resolver =
            CompileInputResolver::open(&root).expect("compile input resolver should open");
        let mut output = Vec::new();
        resolver
            .write_lex_csv_with_limit(&mut output, Some(3))
            .expect("lex.csv should render");

        let rendered = String::from_utf8(output).expect("lex.csv output should be UTF-8");
        let lines: Vec<_> = rendered.lines().collect();

        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|line| line.split(',').count() >= 5));
    }

    #[test]
    fn writes_checked_in_unk_def_rows_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let resolver =
            CompileInputResolver::open(&root).expect("compile input resolver should open");
        let mut output = Vec::new();
        resolver
            .write_unk_def_with_limit(&mut output, Some(3))
            .expect("unk.def should render");

        let rendered = String::from_utf8(output).expect("unk.def output should be UTF-8");
        let lines: Vec<_> = rendered.lines().collect();

        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("DEFAULT,"));
        assert!(lines.iter().all(|line| line.split(',').count() >= 5));
    }
}
