use std::{
    io::{self, Read, Write},
    path::Path,
};

use thiserror::Error;
use vibrato_rkyv::{
    dictionary::{DictionaryInner, SystemDictionaryBuilder},
    errors::VibratoError,
};

use crate::decoder::matrix::{MatrixParseError, MatrixView};
use crate::resolver::{
    CharDefExportError, CharDefResolver, CompileInputExportError, CompileInputResolver,
    MatrixDefExportError, MatrixDefOutputMode, MatrixDefResolver,
};

/// Default zstd compression level used by `vibrato-rkyv`'s compiler.
pub const DEFAULT_ZSTD_COMPRESSION_LEVEL: i32 = 19;

/// Errors raised while encoding reconstructed MeCab data into a `vibrato-rkyv` dictionary.
#[derive(Debug, Error)]
pub enum VibratoRkyvEncodeError {
    #[error(transparent)]
    CompileInput(#[from] CompileInputExportError),
    #[error(transparent)]
    CharDef(#[from] CharDefExportError),
    #[error(transparent)]
    MatrixDef(#[from] MatrixDefExportError),
    #[error("vibrato-rkyv failed to build the dictionary: {0}")]
    Vibrato(#[from] VibratoError),
    #[error("failed to encode dictionary output: {source}")]
    Io {
        #[source]
        source: io::Error,
    },
}

/// Encoder that rebuilds text inputs in memory and writes a final `dic.zst` stream.
#[derive(Debug)]
pub struct VibratoRkyvEncoder {
    compile_inputs: CompileInputResolver,
    char_def: CharDefResolver,
    matrix_def: MatrixDefResolver,
}

impl VibratoRkyvEncoder {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, VibratoRkyvEncodeError> {
        let root = root.as_ref();
        Ok(Self {
            compile_inputs: CompileInputResolver::open(root)?,
            char_def: CharDefResolver::open(root)?,
            matrix_def: MatrixDefResolver::open(root)?,
        })
    }

    pub fn compile_inputs(&self) -> &CompileInputResolver {
        &self.compile_inputs
    }

    pub fn char_def(&self) -> &CharDefResolver {
        &self.char_def
    }

    pub fn matrix_def(&self) -> &MatrixDefResolver {
        &self.matrix_def
    }

    /// Builds a `vibrato-rkyv` `DictionaryInner` directly from reconstructed sources.
    pub fn build_dictionary_inner(&self) -> Result<DictionaryInner, VibratoRkyvEncodeError> {
        let mut lex_csv = Vec::new();
        self.compile_inputs.write_lex_csv(&mut lex_csv)?;

        let mut char_def = Vec::new();
        self.char_def.write_char_def(&mut char_def)?;

        let mut unk_def = Vec::new();
        self.compile_inputs.write_unk_def(&mut unk_def)?;

        let matrix = self.matrix_def.matrix()?;
        build_dictionary_inner_from_sources(
            lex_csv.as_slice(),
            matrix,
            char_def.as_slice(),
            unk_def.as_slice(),
        )
    }

    /// Writes an uncompressed `system.dic` in the native `rkyv` format.
    pub fn write_dictionary<W: Write>(&self, writer: &mut W) -> Result<(), VibratoRkyvEncodeError> {
        let dictionary = self.build_dictionary_inner()?;
        dictionary.write(writer)?;
        Ok(())
    }

    /// Writes a compressed `system.dic.zst` using the default compression level.
    pub fn write_dictionary_zstd<W: Write>(&self, writer: W) -> Result<(), VibratoRkyvEncodeError> {
        self.write_dictionary_zstd_with_level(writer, DEFAULT_ZSTD_COMPRESSION_LEVEL)
    }

    /// Writes a compressed `system.dic.zst` using the specified zstd compression level.
    pub fn write_dictionary_zstd_with_level<W: Write>(
        &self,
        writer: W,
        compression_level: i32,
    ) -> Result<(), VibratoRkyvEncodeError> {
        let dictionary = self.build_dictionary_inner()?;
        let mut encoder = zstd::Encoder::new(writer, compression_level)
            .map_err(|source| VibratoRkyvEncodeError::Io { source })?;
        dictionary.write(&mut encoder)?;
        encoder
            .finish()
            .map_err(|source| VibratoRkyvEncodeError::Io { source })?;
        Ok(())
    }
}

fn build_dictionary_inner_from_sources(
    lex_csv: &[u8],
    matrix: MatrixView<'_>,
    char_def: &[u8],
    unk_def: &[u8],
) -> Result<DictionaryInner, VibratoRkyvEncodeError> {
    let matrix_reader = MatrixDefReader::new(matrix, MatrixDefOutputMode::NonZero);

    SystemDictionaryBuilder::from_readers(lex_csv, matrix_reader, char_def, unk_def)
        .map_err(VibratoRkyvEncodeError::from)
}

#[derive(Debug)]
struct MatrixDefReader<'a> {
    matrix: MatrixView<'a>,
    mode: MatrixDefOutputMode,
    pending: Vec<u8>,
    pending_offset: usize,
    next_right_context_id: usize,
    next_left_context_id: usize,
    emitted_header: bool,
    finished: bool,
}

impl<'a> MatrixDefReader<'a> {
    fn new(matrix: MatrixView<'a>, mode: MatrixDefOutputMode) -> Self {
        Self {
            matrix,
            mode,
            pending: Vec::new(),
            pending_offset: 0,
            next_right_context_id: 0,
            next_left_context_id: 0,
            emitted_header: false,
            finished: false,
        }
    }

    fn refill_pending(&mut self) -> io::Result<()> {
        if self.pending_offset < self.pending.len() || self.finished {
            return Ok(());
        }

        self.pending.clear();
        self.pending_offset = 0;

        if !self.emitted_header {
            self.pending = format!(
                "{} {}\n",
                self.matrix.right_context_size(),
                self.matrix.left_context_size(),
            )
            .into_bytes();
            self.emitted_header = true;
            return Ok(());
        }

        while self.next_left_context_id < self.matrix.left_context_size() {
            let right_context_id = self.next_right_context_id;
            let left_context_id = self.next_left_context_id;
            self.advance_cursor();

            let cost = self
                .matrix
                .transition_cost(right_context_id, left_context_id)
                .map_err(matrix_reader_io_error)?;
            if !self.mode.includes(cost) {
                continue;
            }

            self.pending = format!("{right_context_id} {left_context_id} {cost}\n").into_bytes();
            return Ok(());
        }

        self.finished = true;
        Ok(())
    }

    fn advance_cursor(&mut self) {
        self.next_right_context_id += 1;
        if self.next_right_context_id == self.matrix.right_context_size() {
            self.next_right_context_id = 0;
            self.next_left_context_id += 1;
        }
    }
}

impl Read for MatrixDefReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        self.refill_pending()?;
        if self.pending_offset == self.pending.len() {
            return Ok(0);
        }

        let remaining = &self.pending[self.pending_offset..];
        let copy_len = remaining.len().min(buf.len());
        buf[..copy_len].copy_from_slice(&remaining[..copy_len]);
        self.pending_offset += copy_len;
        Ok(copy_len)
    }
}

fn matrix_reader_io_error(source: MatrixParseError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::matrix::MatrixView;
    use vibrato_rkyv::{Dictionary, Tokenizer};

    #[test]
    fn streams_sparse_matrix_def_rows() {
        let bytes = [3, 0, 2, 0, 0, 0, 2, 0, 0, 0, 255, 255, 0, 0, 4, 0];
        let matrix = MatrixView::parse(&bytes).expect("matrix should parse");
        let mut reader = MatrixDefReader::new(matrix, MatrixDefOutputMode::NonZero);
        let mut output = String::new();
        reader
            .read_to_string(&mut output)
            .expect("matrix reader should stream utf-8 text");

        assert_eq!(output, "3 2\n1 0 2\n0 1 -1\n2 1 4\n");
    }

    #[test]
    fn builds_dictionary_from_small_sources() {
        let lex_csv = "京都,0,0,5,京都,名詞\n東京都,0,0,9,東京都,名詞\n";
        let char_def = "DEFAULT 0 1 0\n";
        let unk_def = "DEFAULT,0,0,100,*\n";
        let matrix_bytes = [1, 0, 1, 0, 0, 0];
        let matrix = MatrixView::parse(&matrix_bytes).expect("matrix should parse");

        let dictionary_inner = build_dictionary_inner_from_sources(
            lex_csv.as_bytes(),
            matrix,
            char_def.as_bytes(),
            unk_def.as_bytes(),
        )
        .expect("dictionary should build from small sources");
        let mut raw_dictionary = Vec::new();
        dictionary_inner
            .write(&mut raw_dictionary)
            .expect("raw dictionary should serialize");
        assert!(raw_dictionary.starts_with(b"VibratoTokenizerRkyv 0.6\n"));

        let mut compressed_dictionary = Vec::new();
        let mut encoder =
            zstd::Encoder::new(&mut compressed_dictionary, DEFAULT_ZSTD_COMPRESSION_LEVEL)
                .expect("zstd encoder should start");
        dictionary_inner
            .write(&mut encoder)
            .expect("compressed dictionary should serialize");
        encoder.finish().expect("zstd encoder should finish");
        let decompressed = zstd::decode_all(compressed_dictionary.as_slice())
            .expect("compressed dictionary should decompress");
        assert_eq!(decompressed, raw_dictionary);

        let dictionary =
            Dictionary::read(raw_dictionary.as_slice()).expect("dictionary should load");
        let tokenizer = Tokenizer::new(dictionary);
        let mut worker = tokenizer.new_worker();
        worker.reset_sentence("京都東京都");
        worker.tokenize();

        assert_eq!(worker.num_tokens(), 2);
        assert_eq!(worker.token(0).surface(), "京都");
        assert_eq!(worker.token(1).surface(), "東京都");
    }
}
