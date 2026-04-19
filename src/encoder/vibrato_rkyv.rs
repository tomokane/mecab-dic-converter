use std::{
    io::{self, Write},
    path::Path,
    sync::mpsc::Sender,
};

use thiserror::Error;
use vibrato_rkyv::{
    dictionary::{
        DictionaryInner, SystemDictionaryBuildProgress, SystemDictionaryBuildProgressUnit,
        SystemDictionaryBuildStage, SystemDictionaryBuilder,
    },
    errors::VibratoError,
};

use crate::decoder::matrix::MatrixView;
use crate::resolver::{
    CharDefExportError, CharDefResolver, CompileInputExportError, CompileInputResolver,
    MatrixDefExportError, MatrixDefResolver,
};

/// Default zstd compression level used by `vibrato-rkyv`'s compiler.
pub const DEFAULT_ZSTD_COMPRESSION_LEVEL: i32 = 19;
const DEFAULT_ZSTD_MAX_WORKERS: usize = 8;
const ZSTD_WORKERS_ENV_VAR: &str = "MECAB_DIC_CONVERTER_ZSTD_WORKERS";
const MIN_PROGRESS_UPDATE_STEP: u64 = 1;

/// High-level phase in the MeCab-to-Vibrato conversion pipeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VibratoRkyvEncodeStage {
    ReconstructLexCsv,
    ReconstructCharDef,
    ReconstructUnkDef,
    BuildDictionary,
    BuildMatrixConnector,
    SerializeDictionary,
    CompressDictionary,
    Finished,
}

/// Unit used by a [`VibratoRkyvEncodeProgress`] update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VibratoRkyvEncodeProgressUnit {
    Rows,
    MatrixCells,
    Bytes,
    Steps,
}

/// Progress event emitted while converting a compiled MeCab dictionary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VibratoRkyvEncodeProgress {
    stage: VibratoRkyvEncodeStage,
    unit: VibratoRkyvEncodeProgressUnit,
    completed: u64,
    total: Option<u64>,
}

impl VibratoRkyvEncodeProgress {
    const fn new(
        stage: VibratoRkyvEncodeStage,
        unit: VibratoRkyvEncodeProgressUnit,
        completed: u64,
        total: Option<u64>,
    ) -> Self {
        Self {
            stage,
            unit,
            completed,
            total,
        }
    }

    pub fn stage(&self) -> VibratoRkyvEncodeStage {
        self.stage
    }

    pub fn unit(&self) -> VibratoRkyvEncodeProgressUnit {
        self.unit
    }

    pub fn completed(&self) -> u64 {
        self.completed
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn fraction(&self) -> Option<f64> {
        self.total
            .filter(|total| *total > 0)
            .map(|total| self.completed as f64 / total as f64)
    }
}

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
        self.build_dictionary_inner_with_progress(|_| {})
    }

    /// Builds a `DictionaryInner` and emits progress events for GUI or CLI progress reporting.
    pub fn build_dictionary_inner_with_progress<F>(
        &self,
        mut progress: F,
    ) -> Result<DictionaryInner, VibratoRkyvEncodeError>
    where
        F: FnMut(VibratoRkyvEncodeProgress),
    {
        self.build_dictionary_inner_with_progress_callback(&mut progress)
    }

    /// Builds a `DictionaryInner` and forwards progress events to a standard mpsc sender.
    ///
    /// Dropped receivers do not abort the conversion; send failures are ignored.
    pub fn build_dictionary_inner_with_progress_sender(
        &self,
        progress_sender: &Sender<VibratoRkyvEncodeProgress>,
    ) -> Result<DictionaryInner, VibratoRkyvEncodeError> {
        let progress_sender = progress_sender.clone();
        self.build_dictionary_inner_with_progress(move |progress| {
            forward_progress_to_sender(&progress_sender, progress);
        })
    }

    fn build_dictionary_inner_with_progress_callback(
        &self,
        progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
    ) -> Result<DictionaryInner, VibratoRkyvEncodeError> {
        let mut lex_csv = Vec::new();
        self.compile_inputs.write_lex_csv_with_progress(
            &mut lex_csv,
            &mut |completed, total| {
                emit_progress(
                    progress,
                    VibratoRkyvEncodeStage::ReconstructLexCsv,
                    VibratoRkyvEncodeProgressUnit::Rows,
                    completed as u64,
                    Some(total as u64),
                );
            },
        )?;

        emit_progress(
            progress,
            VibratoRkyvEncodeStage::ReconstructCharDef,
            VibratoRkyvEncodeProgressUnit::Steps,
            0,
            Some(1),
        );
        let mut char_def = Vec::new();
        self.char_def.write_char_def(&mut char_def)?;
        emit_progress(
            progress,
            VibratoRkyvEncodeStage::ReconstructCharDef,
            VibratoRkyvEncodeProgressUnit::Steps,
            1,
            Some(1),
        );

        let mut unk_def = Vec::new();
        self.compile_inputs.write_unk_def_with_progress(
            &mut unk_def,
            &mut |completed, total| {
                emit_progress(
                    progress,
                    VibratoRkyvEncodeStage::ReconstructUnkDef,
                    VibratoRkyvEncodeProgressUnit::Rows,
                    completed as u64,
                    Some(total as u64),
                );
            },
        )?;

        let matrix = self.matrix_def.matrix()?;
        build_dictionary_inner_from_sources_with_progress(
            lex_csv.as_slice(),
            matrix,
            char_def.as_slice(),
            unk_def.as_slice(),
            progress,
        )
    }

    /// Writes an uncompressed `system.dic` in the native `rkyv` format.
    pub fn write_dictionary<W: Write>(&self, writer: &mut W) -> Result<(), VibratoRkyvEncodeError> {
        self.write_dictionary_with_progress(writer, |_| {})
    }

    /// Writes an uncompressed `system.dic` and emits progress events.
    pub fn write_dictionary_with_progress<W, F>(
        &self,
        writer: &mut W,
        mut progress: F,
    ) -> Result<(), VibratoRkyvEncodeError>
    where
        W: Write,
        F: FnMut(VibratoRkyvEncodeProgress),
    {
        let dictionary = self.build_dictionary_inner_with_progress_callback(&mut progress)?;
        write_dictionary_to_writer_with_progress(&dictionary, writer, &mut progress)?;
        emit_progress(
            &mut progress,
            VibratoRkyvEncodeStage::Finished,
            VibratoRkyvEncodeProgressUnit::Steps,
            1,
            Some(1),
        );
        Ok(())
    }

    /// Writes an uncompressed `system.dic` and forwards progress events to a standard mpsc sender.
    ///
    /// Dropped receivers do not abort the conversion; send failures are ignored.
    pub fn write_dictionary_with_progress_sender<W: Write>(
        &self,
        writer: &mut W,
        progress_sender: &Sender<VibratoRkyvEncodeProgress>,
    ) -> Result<(), VibratoRkyvEncodeError> {
        let progress_sender = progress_sender.clone();
        self.write_dictionary_with_progress(writer, move |progress| {
            forward_progress_to_sender(&progress_sender, progress);
        })
    }

    /// Writes a compressed `system.dic.zst` using the default compression level.
    pub fn write_dictionary_zstd<W: Write>(&self, writer: W) -> Result<(), VibratoRkyvEncodeError> {
        self.write_dictionary_zstd_with_progress(writer, |_| {})
    }

    /// Writes a compressed `system.dic.zst` and emits progress events.
    pub fn write_dictionary_zstd_with_progress<W, F>(
        &self,
        writer: W,
        progress: F,
    ) -> Result<(), VibratoRkyvEncodeError>
    where
        W: Write,
        F: FnMut(VibratoRkyvEncodeProgress),
    {
        self.write_dictionary_zstd_with_level_and_progress(
            writer,
            DEFAULT_ZSTD_COMPRESSION_LEVEL,
            progress,
        )
    }

    /// Writes a compressed `system.dic.zst` and forwards progress events to a standard mpsc sender.
    ///
    /// Dropped receivers do not abort the conversion; send failures are ignored.
    pub fn write_dictionary_zstd_with_progress_sender<W: Write>(
        &self,
        writer: W,
        progress_sender: &Sender<VibratoRkyvEncodeProgress>,
    ) -> Result<(), VibratoRkyvEncodeError> {
        self.write_dictionary_zstd_with_level_and_progress_sender(
            writer,
            DEFAULT_ZSTD_COMPRESSION_LEVEL,
            progress_sender,
        )
    }

    /// Writes a compressed `system.dic.zst` using the specified zstd compression level.
    pub fn write_dictionary_zstd_with_level<W: Write>(
        &self,
        writer: W,
        compression_level: i32,
    ) -> Result<(), VibratoRkyvEncodeError> {
        self.write_dictionary_zstd_with_level_and_progress(writer, compression_level, |_| {})
    }

    /// Writes a compressed `system.dic.zst` using the specified zstd compression level and emits progress events.
    pub fn write_dictionary_zstd_with_level_and_progress<W, F>(
        &self,
        writer: W,
        compression_level: i32,
        mut progress: F,
    ) -> Result<(), VibratoRkyvEncodeError>
    where
        W: Write,
        F: FnMut(VibratoRkyvEncodeProgress),
    {
        let dictionary = self.build_dictionary_inner_with_progress_callback(&mut progress)?;
        write_dictionary_zstd_to_writer_with_progress(
            &dictionary,
            writer,
            compression_level,
            &mut progress,
        )?;
        emit_progress(
            &mut progress,
            VibratoRkyvEncodeStage::Finished,
            VibratoRkyvEncodeProgressUnit::Steps,
            1,
            Some(1),
        );
        Ok(())
    }

    /// Writes a compressed `system.dic.zst` with the specified zstd level and forwards progress events to a standard mpsc sender.
    ///
    /// Dropped receivers do not abort the conversion; send failures are ignored.
    pub fn write_dictionary_zstd_with_level_and_progress_sender<W: Write>(
        &self,
        writer: W,
        compression_level: i32,
        progress_sender: &Sender<VibratoRkyvEncodeProgress>,
    ) -> Result<(), VibratoRkyvEncodeError> {
        let progress_sender = progress_sender.clone();
        self.write_dictionary_zstd_with_level_and_progress(
            writer,
            compression_level,
            move |progress| {
                forward_progress_to_sender(&progress_sender, progress);
            },
        )
    }
}

fn configured_zstd_worker_count() -> u32 {
    let Some(value) = std::env::var_os(ZSTD_WORKERS_ENV_VAR) else {
        return default_zstd_worker_count();
    };

    let Ok(value) = value.into_string() else {
        log::warn!(
            "ignoring non-UTF-8 value in {} and falling back to default worker count",
            ZSTD_WORKERS_ENV_VAR
        );
        return default_zstd_worker_count();
    };

    match value.parse::<u32>() {
        Ok(worker_count) => worker_count,
        Err(error) => {
            log::warn!(
                "ignoring invalid {}={} ({}) and falling back to default worker count",
                ZSTD_WORKERS_ENV_VAR,
                value,
                error,
            );
            default_zstd_worker_count()
        }
    }
}

fn default_zstd_worker_count() -> u32 {
    std::thread::available_parallelism()
        .map(|parallelism| parallelism.get().min(DEFAULT_ZSTD_MAX_WORKERS) as u32)
        .unwrap_or(1)
}

fn emit_progress(
    progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
    stage: VibratoRkyvEncodeStage,
    unit: VibratoRkyvEncodeProgressUnit,
    completed: u64,
    total: Option<u64>,
) {
    progress(VibratoRkyvEncodeProgress::new(
        stage, unit, completed, total,
    ));
}

fn forward_progress_to_sender(
    progress_sender: &Sender<VibratoRkyvEncodeProgress>,
    progress: VibratoRkyvEncodeProgress,
) {
    let _ = progress_sender.send(progress);
}

fn progress_report_interval(total: u64) -> u64 {
    (total / 100).max(MIN_PROGRESS_UPDATE_STEP)
}

fn emit_build_dictionary_progress(
    progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
    build_progress: SystemDictionaryBuildProgress,
) {
    if build_progress.stage() == SystemDictionaryBuildStage::ParseConnector {
        return;
    }

    emit_progress(
        progress,
        VibratoRkyvEncodeStage::BuildDictionary,
        map_build_progress_unit(build_progress.unit()),
        build_progress.completed(),
        Some(build_progress.total()),
    );
}

fn map_build_progress_unit(
    unit: SystemDictionaryBuildProgressUnit,
) -> VibratoRkyvEncodeProgressUnit {
    match unit {
        SystemDictionaryBuildProgressUnit::Bytes => VibratoRkyvEncodeProgressUnit::Bytes,
        SystemDictionaryBuildProgressUnit::Rows => VibratoRkyvEncodeProgressUnit::Rows,
        SystemDictionaryBuildProgressUnit::Steps => VibratoRkyvEncodeProgressUnit::Steps,
    }
}

#[cfg(test)]
fn build_dictionary_inner_from_sources(
    lex_csv: &[u8],
    matrix: MatrixView<'_>,
    char_def: &[u8],
    unk_def: &[u8],
) -> Result<DictionaryInner, VibratoRkyvEncodeError> {
    let matrix_costs = build_matrix_connector_costs(&matrix);

    SystemDictionaryBuilder::from_readers_with_matrix_costs(
        lex_csv,
        matrix_costs,
        matrix.right_context_size(),
        matrix.left_context_size(),
        char_def,
        unk_def,
    )
    .map_err(VibratoRkyvEncodeError::from)
}

fn build_dictionary_inner_from_sources_with_progress(
    lex_csv: &[u8],
    matrix: MatrixView<'_>,
    char_def: &[u8],
    unk_def: &[u8],
    progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
) -> Result<DictionaryInner, VibratoRkyvEncodeError> {
    let matrix_costs = build_matrix_connector_costs_with_progress(&matrix, progress);

    SystemDictionaryBuilder::from_readers_with_matrix_costs_and_progress(
        lex_csv,
        matrix_costs,
        matrix.right_context_size(),
        matrix.left_context_size(),
        char_def,
        unk_def,
        |build_progress| emit_build_dictionary_progress(progress, build_progress),
    )
    .map_err(VibratoRkyvEncodeError::from)
}

#[cfg(test)]
fn build_matrix_connector_costs(matrix: &MatrixView<'_>) -> Vec<i16> {
    matrix.costs().iter().map(|cost| cost.get()).collect()
}

fn build_matrix_connector_costs_with_progress(
    matrix: &MatrixView<'_>,
    progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
) -> Vec<i16> {
    let total_cells = matrix.len() as u64;
    emit_progress(
        progress,
        VibratoRkyvEncodeStage::BuildMatrixConnector,
        VibratoRkyvEncodeProgressUnit::MatrixCells,
        0,
        Some(total_cells),
    );

    let report_interval = progress_report_interval(total_cells);
    let mut last_reported = 0;
    let mut matrix_costs = Vec::with_capacity(matrix.len());

    for cost in matrix.costs() {
        matrix_costs.push(cost.get());
        let completed = matrix_costs.len() as u64;
        if completed == total_cells || completed >= last_reported + report_interval {
            last_reported = completed;
            emit_progress(
                progress,
                VibratoRkyvEncodeStage::BuildMatrixConnector,
                VibratoRkyvEncodeProgressUnit::MatrixCells,
                completed,
                Some(total_cells),
            );
        }
    }

    if last_reported != total_cells {
        emit_progress(
            progress,
            VibratoRkyvEncodeStage::BuildMatrixConnector,
            VibratoRkyvEncodeProgressUnit::MatrixCells,
            total_cells,
            Some(total_cells),
        );
    }

    matrix_costs
}

fn write_dictionary_to_writer_with_progress<W>(
    dictionary: &DictionaryInner,
    writer: &mut W,
    progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
) -> Result<(), VibratoRkyvEncodeError>
where
    W: Write,
{
    let total_bytes = count_serialized_dictionary_bytes(dictionary)?;
    emit_progress(
        progress,
        VibratoRkyvEncodeStage::SerializeDictionary,
        VibratoRkyvEncodeProgressUnit::Bytes,
        0,
        Some(total_bytes),
    );
    let mut writer = ProgressWrite::new(
        writer,
        VibratoRkyvEncodeStage::SerializeDictionary,
        VibratoRkyvEncodeProgressUnit::Bytes,
        total_bytes,
        progress,
    );
    dictionary.write(&mut writer)?;
    writer
        .finish()
        .map_err(|source| VibratoRkyvEncodeError::Io { source })?;
    Ok(())
}

fn write_dictionary_zstd_to_writer_with_progress<W>(
    dictionary: &DictionaryInner,
    writer: W,
    compression_level: i32,
    progress: &mut impl FnMut(VibratoRkyvEncodeProgress),
) -> Result<(), VibratoRkyvEncodeError>
where
    W: Write,
{
    let total_bytes = count_serialized_dictionary_bytes(dictionary)?;
    emit_progress(
        progress,
        VibratoRkyvEncodeStage::CompressDictionary,
        VibratoRkyvEncodeProgressUnit::Bytes,
        0,
        Some(total_bytes),
    );
    let mut encoder = zstd::Encoder::new(writer, compression_level)
        .map_err(|source| VibratoRkyvEncodeError::Io { source })?;
    encoder
        .multithread(configured_zstd_worker_count())
        .map_err(|source| VibratoRkyvEncodeError::Io { source })?;
    let mut writer = ProgressWrite::new(
        encoder,
        VibratoRkyvEncodeStage::CompressDictionary,
        VibratoRkyvEncodeProgressUnit::Bytes,
        total_bytes,
        progress,
    );
    dictionary.write(&mut writer)?;
    let encoder = writer.into_inner();
    encoder
        .finish()
        .map_err(|source| VibratoRkyvEncodeError::Io { source })?;
    Ok(())
}

fn count_serialized_dictionary_bytes(
    dictionary: &DictionaryInner,
) -> Result<u64, VibratoRkyvEncodeError> {
    let mut writer = ByteCountWriter::default();
    dictionary.write(&mut writer)?;
    Ok(writer.bytes_written())
}

#[derive(Debug, Default)]
struct ByteCountWriter {
    bytes_written: u64,
}

impl ByteCountWriter {
    fn bytes_written(&self) -> u64 {
        self.bytes_written
    }
}

impl Write for ByteCountWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes_written += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct ProgressWrite<'a, W, F> {
    inner: W,
    stage: VibratoRkyvEncodeStage,
    unit: VibratoRkyvEncodeProgressUnit,
    total_bytes: u64,
    written_bytes: u64,
    next_report_at: u64,
    report_interval: u64,
    callback: &'a mut F,
}

impl<'a, W, F> ProgressWrite<'a, W, F>
where
    W: Write,
    F: FnMut(VibratoRkyvEncodeProgress),
{
    fn new(
        inner: W,
        stage: VibratoRkyvEncodeStage,
        unit: VibratoRkyvEncodeProgressUnit,
        total_bytes: u64,
        callback: &'a mut F,
    ) -> Self {
        Self {
            inner,
            stage,
            unit,
            total_bytes,
            written_bytes: 0,
            next_report_at: progress_report_interval(total_bytes),
            report_interval: progress_report_interval(total_bytes),
            callback,
        }
    }

    fn finish(&mut self) -> io::Result<()> {
        self.flush()?;
        if self.written_bytes != self.total_bytes {
            emit_progress(
                &mut self.callback,
                self.stage,
                self.unit,
                self.total_bytes,
                Some(self.total_bytes),
            );
            self.written_bytes = self.total_bytes;
        }
        Ok(())
    }

    fn into_inner(self) -> W {
        self.inner
    }
}

impl<W, F> Write for ProgressWrite<'_, W, F>
where
    W: Write,
    F: FnMut(VibratoRkyvEncodeProgress),
{
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.written_bytes += written as u64;
        if self.written_bytes == self.total_bytes || self.written_bytes >= self.next_report_at {
            emit_progress(
                &mut self.callback,
                self.stage,
                self.unit,
                self.written_bytes,
                Some(self.total_bytes),
            );
            while self.next_report_at <= self.written_bytes {
                self.next_report_at += self.report_interval;
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::matrix::MatrixView;
    use std::sync::mpsc;
    use vibrato_rkyv::{Dictionary, Tokenizer};

    #[test]
    fn copies_matrix_connector_costs_with_progress() {
        let bytes = [3, 0, 2, 0, 0, 0, 2, 0, 0, 0, 255, 255, 0, 0, 4, 0];
        let matrix = MatrixView::parse(&bytes).expect("matrix should parse");
        let mut progress_events = Vec::new();
        let copied = build_matrix_connector_costs_with_progress(&matrix, &mut |progress| {
            progress_events.push(progress)
        });

        assert_eq!(copied, vec![0, 2, 0, -1, 0, 4]);
        assert_eq!(
            progress_events.first().map(|progress| progress.completed()),
            Some(0)
        );
        assert_eq!(
            progress_events.last().map(|progress| progress.completed()),
            Some(6)
        );
        assert!(
            progress_events.iter().all(|progress| {
                progress.stage() == VibratoRkyvEncodeStage::BuildMatrixConnector
            })
        );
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

        let mut progress_events = Vec::new();
        let mut compressed_dictionary_with_progress = Vec::new();
        write_dictionary_zstd_to_writer_with_progress(
            &dictionary_inner,
            &mut compressed_dictionary_with_progress,
            DEFAULT_ZSTD_COMPRESSION_LEVEL,
            &mut |progress| progress_events.push(progress),
        )
        .expect("progress-aware dictionary writer should serialize");
        let decompressed = zstd::decode_all(compressed_dictionary_with_progress.as_slice())
            .expect("progress-aware compressed dictionary should decompress");
        assert_eq!(decompressed, raw_dictionary);
        assert!(progress_events.iter().any(|progress| {
            progress.stage() == VibratoRkyvEncodeStage::CompressDictionary
                && progress.completed() == 0
        }));
        assert!(progress_events.iter().any(|progress| {
            progress.stage() == VibratoRkyvEncodeStage::CompressDictionary
                && progress.completed() == progress.total().unwrap_or_default()
        }));

        let matrix = MatrixView::parse(&matrix_bytes).expect("matrix should parse");
        let mut build_progress_events = Vec::new();
        build_dictionary_inner_from_sources_with_progress(
            lex_csv.as_bytes(),
            matrix,
            char_def.as_bytes(),
            unk_def.as_bytes(),
            &mut |progress| build_progress_events.push(progress),
        )
        .expect("progress-aware build should succeed");
        let build_dictionary_events: Vec<_> = build_progress_events
            .iter()
            .copied()
            .filter(|progress| progress.stage() == VibratoRkyvEncodeStage::BuildDictionary)
            .collect();
        assert!(build_dictionary_events.len() > 2);
        assert!(build_dictionary_events.iter().any(|progress| {
            progress.unit() == VibratoRkyvEncodeProgressUnit::Bytes && progress.completed() == 0
        }));
        assert!(
            build_dictionary_events
                .iter()
                .any(|progress| { progress.completed() == progress.total().unwrap_or_default() })
        );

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

    #[test]
    fn forwards_progress_to_sender() {
        let (sender, receiver) = mpsc::channel();
        let progress = VibratoRkyvEncodeProgress::new(
            VibratoRkyvEncodeStage::BuildDictionary,
            VibratoRkyvEncodeProgressUnit::Steps,
            1,
            Some(3),
        );

        forward_progress_to_sender(&sender, progress);

        assert_eq!(receiver.recv().expect("progress should be sent"), progress);
    }

    #[test]
    fn ignores_closed_progress_sender() {
        let (sender, receiver) = mpsc::channel();
        drop(receiver);

        forward_progress_to_sender(
            &sender,
            VibratoRkyvEncodeProgress::new(
                VibratoRkyvEncodeStage::Finished,
                VibratoRkyvEncodeProgressUnit::Steps,
                1,
                Some(1),
            ),
        );
    }
}
