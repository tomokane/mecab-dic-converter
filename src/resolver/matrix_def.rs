use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::decoder::dic::{DictionaryFile, DictionaryParseError, DictionaryView};
use crate::decoder::matrix::{MATRIX_FILE_NAME, MatrixFile, MatrixParseError, MatrixView};
use crate::decoder::resource::SYS_DIC_FILE_NAME;

/// Which matrix rows should be emitted when reconstructing `matrix.def`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatrixDefOutputMode {
    All,
    NonZero,
}

impl MatrixDefOutputMode {
    pub fn includes(&self, cost: i16) -> bool {
        match self {
            Self::All => true,
            Self::NonZero => cost != 0,
        }
    }
}

/// Errors raised while reconstructing `matrix.def` from compiled artifacts.
#[derive(Debug, Error)]
pub enum MatrixDefExportError {
    #[error(transparent)]
    Matrix(#[from] MatrixParseError),
    #[error(transparent)]
    Dictionary(#[from] DictionaryParseError),
    #[error(
        "matrix.bin dimensions do not match sys.dic token contexts: matrix right={matrix_right_context_size}, matrix left={matrix_left_context_size}, sys.dic max right={dictionary_right_context_size}, sys.dic max left={dictionary_left_context_size}"
    )]
    ContextSizeMismatch {
        matrix_right_context_size: usize,
        matrix_left_context_size: usize,
        dictionary_right_context_size: usize,
        dictionary_left_context_size: usize,
    },
    #[error("failed to write matrix.def output: {source}")]
    Io {
        #[source]
        source: io::Error,
    },
}

/// Resolver that reconstructs `matrix.def`-equivalent text from `matrix.bin`.
#[derive(Debug)]
pub struct MatrixDefResolver {
    matrix_path: PathBuf,
    matrix_file: MatrixFile,
    system_dictionary_path: PathBuf,
    system_dictionary_file: DictionaryFile,
}

impl MatrixDefResolver {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, MatrixDefExportError> {
        let root = root.as_ref();
        let matrix_path = root.join(MATRIX_FILE_NAME);
        let matrix_file = MatrixFile::open(&matrix_path)?;
        let system_dictionary_path = root.join(SYS_DIC_FILE_NAME);
        let system_dictionary_file = DictionaryFile::open(&system_dictionary_path)?;

        let resolver = Self {
            matrix_path,
            matrix_file,
            system_dictionary_path,
            system_dictionary_file,
        };
        resolver.validate_against_dictionary()?;
        Ok(resolver)
    }

    pub fn matrix_path(&self) -> &Path {
        &self.matrix_path
    }

    pub fn system_dictionary_path(&self) -> &Path {
        &self.system_dictionary_path
    }

    pub fn matrix(&self) -> Result<MatrixView<'_>, MatrixDefExportError> {
        Ok(self.matrix_file.parse()?)
    }

    pub fn system_dictionary(&self) -> Result<DictionaryView<'_>, MatrixDefExportError> {
        Ok(self.system_dictionary_file.parse()?)
    }

    pub fn validate_against_dictionary(&self) -> Result<(), MatrixDefExportError> {
        validate_matrix_against_dictionary(self.matrix_file.parse()?, self.system_dictionary_file.parse()?)
    }

    pub fn write_matrix_def<W: Write>(
        &self,
        writer: &mut W,
        mode: MatrixDefOutputMode,
    ) -> Result<(), MatrixDefExportError> {
        let matrix = self.matrix_file.parse()?;
        let dictionary = self.system_dictionary_file.parse()?;
        validate_matrix_against_dictionary(matrix.clone(), dictionary)?;
        write_matrix_def_from_views(writer, matrix, mode)
    }
}

pub fn validate_matrix_against_dictionary(
    matrix: MatrixView<'_>,
    dictionary: DictionaryView<'_>,
) -> Result<(), MatrixDefExportError> {
    let (dictionary_left_context_size, dictionary_right_context_size) = dictionary_context_sizes(dictionary);
    if matrix.right_context_size() != dictionary_right_context_size
        || matrix.left_context_size() != dictionary_left_context_size
    {
        return Err(MatrixDefExportError::ContextSizeMismatch {
            matrix_right_context_size: matrix.right_context_size(),
            matrix_left_context_size: matrix.left_context_size(),
            dictionary_right_context_size,
            dictionary_left_context_size,
        });
    }

    Ok(())
}

pub fn write_matrix_def_from_views<W: Write>(
    writer: &mut W,
    matrix: MatrixView<'_>,
    mode: MatrixDefOutputMode,
) -> Result<(), MatrixDefExportError> {
    writeln!(writer, "{} {}", matrix.right_context_size(), matrix.left_context_size())
        .map_err(|source| MatrixDefExportError::Io { source })?;

    for left_context_id in 0..matrix.left_context_size() {
        for right_context_id in 0..matrix.right_context_size() {
            let cost = matrix.transition_cost(right_context_id, left_context_id)?;
            if !mode.includes(cost) {
                continue;
            }
            writeln!(
                writer,
                "{} {} {}",
                right_context_id,
                left_context_id,
                cost,
            )
            .map_err(|source| MatrixDefExportError::Io { source })?;
        }
    }

    Ok(())
}

fn dictionary_context_sizes(dictionary: DictionaryView<'_>) -> (usize, usize) {
    let mut max_left_context_id = 0usize;
    let mut max_right_context_id = 0usize;

    for token in dictionary.tokens() {
        max_left_context_id = max_left_context_id.max(usize::from(token.left_context_id()));
        max_right_context_id = max_right_context_id.max(usize::from(token.right_context_id()));
    }

    (max_left_context_id + 1, max_right_context_id + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::dic::{DIC_VERSION, DICTIONARY_HEADER_SIZE, DICTIONARY_MAGIC_ID};
    use crate::decoder::matrix::MATRIX_HEADER_SIZE;

    fn build_matrix_bytes(
        right_context_size: u16,
        left_context_size: u16,
        costs: &[i16],
    ) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MATRIX_HEADER_SIZE + (costs.len() * 2));
        bytes.extend_from_slice(&right_context_size.to_le_bytes());
        bytes.extend_from_slice(&left_context_size.to_le_bytes());
        for cost in costs {
            bytes.extend_from_slice(&cost.to_le_bytes());
        }
        bytes
    }

    fn build_dictionary_bytes(
        right_context_size: u32,
        left_context_size: u32,
        tokens: &[(u16, u16)],
    ) -> Vec<u8> {
        let trie_bytes = [0u8; 8];
        let mut token_bytes = Vec::with_capacity(tokens.len() * 16);
        for (left_context_id, right_context_id) in tokens {
            token_bytes.extend_from_slice(&left_context_id.to_le_bytes());
            token_bytes.extend_from_slice(&right_context_id.to_le_bytes());
            token_bytes.extend_from_slice(&0u16.to_le_bytes());
            token_bytes.extend_from_slice(&0i16.to_le_bytes());
            token_bytes.extend_from_slice(&0u32.to_le_bytes());
            token_bytes.extend_from_slice(&0u32.to_le_bytes());
        }
        let feature_bytes = [0u8; 4];
        let file_size = DICTIONARY_HEADER_SIZE
            + trie_bytes.len()
            + token_bytes.len()
            + feature_bytes.len();
        let mut bytes = Vec::with_capacity(file_size);
        bytes.extend_from_slice(&((file_size as u32) ^ DICTIONARY_MAGIC_ID).to_le_bytes());
        bytes.extend_from_slice(&DIC_VERSION.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&(tokens.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&right_context_size.to_le_bytes());
        bytes.extend_from_slice(&left_context_size.to_le_bytes());
        bytes.extend_from_slice(&(trie_bytes.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(token_bytes.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(feature_bytes.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let mut charset = [0u8; 32];
        charset[..5].copy_from_slice(b"UTF-8");
        bytes.extend_from_slice(&charset);
        bytes.extend_from_slice(&trie_bytes);
        bytes.extend_from_slice(&token_bytes);
        bytes.extend_from_slice(&feature_bytes);
        bytes
    }

    #[test]
    fn writes_sparse_matrix_def_from_synthetic_views() {
        let matrix_bytes = build_matrix_bytes(3, 2, &[0, 2, 0, -1, 0, 4]);
        let matrix = MatrixView::parse(&matrix_bytes).expect("matrix should parse");
        let dictionary_bytes = build_dictionary_bytes(
            3,
            2,
            &[(0, 0), (1, 2)],
        );
        let dictionary = DictionaryView::parse(&dictionary_bytes).expect("dictionary should parse");

        validate_matrix_against_dictionary(matrix.clone(), dictionary)
            .expect("matrix and dictionary dimensions should agree");

        let mut output = Vec::new();
        write_matrix_def_from_views(&mut output, matrix, MatrixDefOutputMode::NonZero)
            .expect("matrix.def should render");
        let rendered = String::from_utf8(output).expect("matrix.def output should be utf-8");

        assert_eq!(rendered, "3 2\n1 0 2\n0 1 -1\n2 1 4\n");
    }

    #[test]
    fn rejects_matrix_when_dictionary_contexts_do_not_match() {
        let matrix_bytes = build_matrix_bytes(3, 2, &[0, 0, 0, 0, 0, 0]);
        let matrix = MatrixView::parse(&matrix_bytes).expect("matrix should parse");
        let dictionary_bytes = build_dictionary_bytes(2, 2, &[(1, 1)]);
        let dictionary = DictionaryView::parse(&dictionary_bytes).expect("dictionary should parse");

        let error = validate_matrix_against_dictionary(matrix, dictionary)
            .expect_err("mismatched dimensions must fail");

        assert!(matches!(error, MatrixDefExportError::ContextSizeMismatch { .. }));
    }

    #[test]
    fn validates_checked_in_matrix_against_sys_dictionary_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let resolver = MatrixDefResolver::open(&root).expect("matrix.def resolver should open");
        resolver
            .validate_against_dictionary()
            .expect("checked-in matrix.bin should match sys.dic");
    }
}