use std::{fs::File, io, path::Path, sync::mpsc::Sender};

use lindera_dictionary::{
    builder::DictionaryBuilder,
    dictionary::{metadata::Metadata, schema::Schema},
    error::LinderaError,
};
use tempfile::Builder as TempDirBuilder;
use thiserror::Error;

use crate::resolver::{
    CharDefExportError, CharDefResolver, CompileInputExportError, CompileInputResolver,
    DebugCsvHeader, DebugCsvResolverError, MatrixDefExportError, MatrixDefOutputMode,
    MatrixDefResolver,
};

const LINDERA_MAX_MATRIX_CONTEXT_SIZE: usize = i16::MAX as usize;

/// High-level phase in the MeCab-to-Lindera conversion pipeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinderaEncodeStage {
    ReconstructLexCsv,
    ReconstructCharDef,
    ReconstructUnkDef,
    ReconstructMatrixDef,
    BuildDictionary,
    Finished,
}

/// Unit used by a [`LinderaEncodeProgress`] update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinderaEncodeProgressUnit {
    Rows,
    Steps,
}

/// Progress event emitted while converting a compiled MeCab dictionary into a Lindera directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinderaEncodeProgress {
    stage: LinderaEncodeStage,
    unit: LinderaEncodeProgressUnit,
    completed: u64,
    total: Option<u64>,
}

impl LinderaEncodeProgress {
    const fn new(
        stage: LinderaEncodeStage,
        unit: LinderaEncodeProgressUnit,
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

    pub fn stage(&self) -> LinderaEncodeStage {
        self.stage
    }

    pub fn unit(&self) -> LinderaEncodeProgressUnit {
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

/// Errors raised while encoding reconstructed MeCab data into a compiled Lindera directory.
#[derive(Debug, Error)]
pub enum LinderaEncodeError {
    #[error(transparent)]
    CompileInput(#[from] CompileInputExportError),
    #[error(transparent)]
    CharDef(#[from] CharDefExportError),
    #[error(transparent)]
    DebugCsv(#[from] DebugCsvResolverError),
    #[error(transparent)]
    MatrixDef(#[from] MatrixDefExportError),
    #[error(
        "compiled Lindera export is not supported for this dictionary: Lindera's current matrix.mtx format stores context sizes as signed 16-bit values, but the dictionary uses right={right_context_size}, left={left_context_size} (max {max_context_size})"
    )]
    UnsupportedMatrixDimensions {
        right_context_size: usize,
        left_context_size: usize,
        max_context_size: usize,
    },
    #[error("lindera-dictionary failed to build the dictionary: {0}")]
    Lindera(#[from] LinderaError),
    #[error("failed to prepare Lindera export files: {source}")]
    Io {
        #[source]
        source: io::Error,
    },
}

/// Encoder that rebuilds MeCab source files and emits a compiled Lindera dictionary directory.
#[derive(Debug)]
pub struct LinderaEncoder {
    dictionary_name: String,
    compile_inputs: CompileInputResolver,
    char_def: CharDefResolver,
    matrix_def: MatrixDefResolver,
    debug_csv_header: DebugCsvHeader,
}

impl LinderaEncoder {
    /// Opens a compiled MeCab dictionary root for Lindera export.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, LinderaEncodeError> {
        let root = root.as_ref();
        Ok(Self {
            dictionary_name: dictionary_name_for_root(root),
            compile_inputs: CompileInputResolver::open(root)?,
            char_def: CharDefResolver::open(root)?,
            matrix_def: MatrixDefResolver::open(root)?,
            debug_csv_header: DebugCsvHeader::load(root)?,
        })
    }

    pub fn dictionary_name(&self) -> &str {
        &self.dictionary_name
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

    /// Writes a compiled Lindera dictionary directory.
    pub fn write_dictionary_dir<P: AsRef<Path>>(
        &self,
        output_dir: P,
    ) -> Result<(), LinderaEncodeError> {
        self.write_dictionary_dir_with_progress(output_dir, |_| {})
    }

    /// Writes a compiled Lindera dictionary directory and emits progress events.
    pub fn write_dictionary_dir_with_progress<P, F>(
        &self,
        output_dir: P,
        mut progress: F,
    ) -> Result<(), LinderaEncodeError>
    where
        P: AsRef<Path>,
        F: FnMut(LinderaEncodeProgress),
    {
        self.write_dictionary_dir_with_progress_callback(output_dir.as_ref(), &mut progress)
    }

    /// Writes a compiled Lindera dictionary directory and forwards progress events to a sender.
    ///
    /// Dropped receivers do not abort the conversion; send failures are ignored.
    pub fn write_dictionary_dir_with_progress_sender<P: AsRef<Path>>(
        &self,
        output_dir: P,
        progress_sender: &Sender<LinderaEncodeProgress>,
    ) -> Result<(), LinderaEncodeError> {
        let progress_sender = progress_sender.clone();
        self.write_dictionary_dir_with_progress(output_dir, move |progress| {
            forward_progress_to_sender(&progress_sender, progress);
        })
    }

    fn write_dictionary_dir_with_progress_callback(
        &self,
        output_dir: &Path,
        progress: &mut impl FnMut(LinderaEncodeProgress),
    ) -> Result<(), LinderaEncodeError> {
        let matrix = self.matrix_def.matrix()?;
        validate_lindera_matrix_dimensions(
            matrix.right_context_size(),
            matrix.left_context_size(),
        )?;

        let input_dir = TempDirBuilder::new()
            .prefix("mecab-dic-converter-lindera-")
            .tempdir()
            .map_err(|source| LinderaEncodeError::Io { source })?;
        let metadata = self.build_metadata()?;

        self.write_source_files(input_dir.path(), progress)?;

        emit_progress(
            progress,
            LinderaEncodeStage::BuildDictionary,
            LinderaEncodeProgressUnit::Steps,
            0,
            Some(1),
        );
        build_dictionary_from_input_dir(input_dir.path(), output_dir, metadata)?;
        emit_progress(
            progress,
            LinderaEncodeStage::BuildDictionary,
            LinderaEncodeProgressUnit::Steps,
            1,
            Some(1),
        );
        emit_progress(
            progress,
            LinderaEncodeStage::Finished,
            LinderaEncodeProgressUnit::Steps,
            1,
            Some(1),
        );

        Ok(())
    }

    fn build_metadata(&self) -> Result<Metadata, LinderaEncodeError> {
        let observed_feature_columns = count_system_feature_columns(&self.compile_inputs)?;
        let feature_column_count = self
            .debug_csv_header
            .feature_column_count(observed_feature_columns);
        Ok(build_lindera_dictionary_metadata(
            &self.dictionary_name,
            &self.debug_csv_header,
            feature_column_count,
        ))
    }

    fn write_source_files(
        &self,
        input_dir: &Path,
        progress: &mut impl FnMut(LinderaEncodeProgress),
    ) -> Result<(), LinderaEncodeError> {
        let mut lex_csv = File::create(input_dir.join("lex.csv"))
            .map_err(|source| LinderaEncodeError::Io { source })?;
        self.compile_inputs.write_lex_csv_with_progress(
            &mut lex_csv,
            &mut |completed, total| {
                emit_progress(
                    progress,
                    LinderaEncodeStage::ReconstructLexCsv,
                    LinderaEncodeProgressUnit::Rows,
                    completed as u64,
                    Some(total as u64),
                );
            },
        )?;

        emit_progress(
            progress,
            LinderaEncodeStage::ReconstructCharDef,
            LinderaEncodeProgressUnit::Steps,
            0,
            Some(1),
        );
        let mut char_def = File::create(input_dir.join("char.def"))
            .map_err(|source| LinderaEncodeError::Io { source })?;
        self.char_def.write_char_def(&mut char_def)?;
        emit_progress(
            progress,
            LinderaEncodeStage::ReconstructCharDef,
            LinderaEncodeProgressUnit::Steps,
            1,
            Some(1),
        );

        let mut unk_def = File::create(input_dir.join("unk.def"))
            .map_err(|source| LinderaEncodeError::Io { source })?;
        self.compile_inputs.write_unk_def_with_progress(
            &mut unk_def,
            &mut |completed, total| {
                emit_progress(
                    progress,
                    LinderaEncodeStage::ReconstructUnkDef,
                    LinderaEncodeProgressUnit::Rows,
                    completed as u64,
                    Some(total as u64),
                );
            },
        )?;

        emit_progress(
            progress,
            LinderaEncodeStage::ReconstructMatrixDef,
            LinderaEncodeProgressUnit::Steps,
            0,
            Some(1),
        );
        let mut matrix_def = File::create(input_dir.join("matrix.def"))
            .map_err(|source| LinderaEncodeError::Io { source })?;
        self.matrix_def
            .write_matrix_def(&mut matrix_def, MatrixDefOutputMode::NonZero)?;
        emit_progress(
            progress,
            LinderaEncodeStage::ReconstructMatrixDef,
            LinderaEncodeProgressUnit::Steps,
            1,
            Some(1),
        );

        Ok(())
    }
}

fn build_dictionary_from_input_dir(
    input_dir: &Path,
    output_dir: &Path,
    metadata: Metadata,
) -> Result<(), LinderaEncodeError> {
    DictionaryBuilder::new(metadata)
        .build_dictionary(input_dir, output_dir)
        .map_err(LinderaEncodeError::from)
}

fn emit_progress(
    progress: &mut impl FnMut(LinderaEncodeProgress),
    stage: LinderaEncodeStage,
    unit: LinderaEncodeProgressUnit,
    completed: u64,
    total: Option<u64>,
) {
    progress(LinderaEncodeProgress::new(stage, unit, completed, total));
}

fn forward_progress_to_sender(
    progress_sender: &Sender<LinderaEncodeProgress>,
    progress: LinderaEncodeProgress,
) {
    let _ = progress_sender.send(progress);
}

fn dictionary_name_for_root(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("mecab-compiled")
        .to_owned()
}

fn validate_lindera_matrix_dimensions(
    right_context_size: usize,
    left_context_size: usize,
) -> Result<(), LinderaEncodeError> {
    if right_context_size > LINDERA_MAX_MATRIX_CONTEXT_SIZE
        || left_context_size > LINDERA_MAX_MATRIX_CONTEXT_SIZE
    {
        return Err(LinderaEncodeError::UnsupportedMatrixDimensions {
            right_context_size,
            left_context_size,
            max_context_size: LINDERA_MAX_MATRIX_CONTEXT_SIZE,
        });
    }

    Ok(())
}

fn count_system_feature_columns(
    compile_inputs: &CompileInputResolver,
) -> Result<usize, LinderaEncodeError> {
    let dictionary = compile_inputs
        .normal_decoder()
        .system_dictionary()
        .map_err(CompileInputExportError::from)?;
    let mut max_columns = 0usize;

    for token in dictionary.tokens() {
        let feature = dictionary
            .feature_for_token(token)
            .map_err(CompileInputExportError::from)?;
        max_columns = max_columns.max(count_feature_columns(feature));
    }

    Ok(max_columns)
}

fn count_feature_columns(feature: &str) -> usize {
    if feature.is_empty() {
        0
    } else {
        feature.split(',').count()
    }
}

fn build_lindera_dictionary_metadata(
    dictionary_name: &str,
    debug_csv_header: &DebugCsvHeader,
    feature_column_count: usize,
) -> Metadata {
    Metadata::new(
        dictionary_name.to_owned(),
        "UTF-8".to_owned(),
        -10_000,
        0,
        0,
        "*".to_owned(),
        true,
        false,
        false,
        build_dictionary_schema(debug_csv_header, feature_column_count),
        build_user_dictionary_schema(),
    )
}

fn build_dictionary_schema(
    debug_csv_header: &DebugCsvHeader,
    feature_column_count: usize,
) -> Schema {
    let mut fields = vec![
        "surface".to_owned(),
        "left_context_id".to_owned(),
        "right_context_id".to_owned(),
        "cost".to_owned(),
    ];

    for index in 0..feature_column_count {
        fields.push(debug_csv_header.feature_field_name(index));
    }

    Schema::new(fields)
}

fn build_user_dictionary_schema() -> Schema {
    Schema::new(vec!["surface".to_owned()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use lindera_dictionary::dictionary::Dictionary;
    use std::{fs, sync::mpsc};
    use tempfile::tempdir;

    #[test]
    fn builds_dictionary_schema_with_feature_def_names() {
        let header =
            DebugCsvHeader::parse(Path::new("feature.def"), "# F[0]: pos1\n# F[1]: reading\n")
                .expect("feature header should parse");
        let schema = build_dictionary_schema(&header, 3);

        assert_eq!(schema.fields[0], "surface");
        assert_eq!(schema.fields[4], "pos1");
        assert_eq!(schema.fields[5], "reading");
        assert_eq!(schema.fields[6], "feature_2");
    }

    #[test]
    fn builds_compiled_dictionary_directory_from_small_sources() {
        let input_dir = tempdir().expect("temp input dir should be created");
        let output_dir = tempdir().expect("temp output dir should be created");

        fs::write(
            input_dir.path().join("lex.csv"),
            "京都,0,0,5,名詞,京都\n東京都,0,0,9,名詞,東京都\n",
        )
        .expect("lex.csv should be written");
        fs::write(input_dir.path().join("char.def"), "DEFAULT 0 1 0\n")
            .expect("char.def should be written");
        fs::write(input_dir.path().join("unk.def"), "DEFAULT,0,0,100,*\n")
            .expect("unk.def should be written");
        fs::write(input_dir.path().join("matrix.def"), "1 1\n0 0 0\n")
            .expect("matrix.def should be written");

        let metadata =
            build_lindera_dictionary_metadata("test-dict", &DebugCsvHeader::default(), 2);
        build_dictionary_from_input_dir(input_dir.path(), output_dir.path(), metadata)
            .expect("compiled Lindera dictionary should build");

        assert!(output_dir.path().join("metadata.json").exists());
        assert!(output_dir.path().join("dict.da").exists());
        assert!(output_dir.path().join("dict.vals").exists());
        assert!(output_dir.path().join("dict.wordsidx").exists());
        assert!(output_dir.path().join("dict.words").exists());
        assert!(output_dir.path().join("matrix.mtx").exists());
        assert!(output_dir.path().join("char_def.bin").exists());
        assert!(output_dir.path().join("unk.bin").exists());

        let dictionary = Dictionary::load_from_path(output_dir.path())
            .expect("compiled Lindera dictionary should load");
        assert_eq!(dictionary.metadata.name, "test-dict");
    }

    #[test]
    fn forwards_progress_to_sender() {
        let (sender, receiver) = mpsc::channel();
        let progress = LinderaEncodeProgress::new(
            LinderaEncodeStage::BuildDictionary,
            LinderaEncodeProgressUnit::Steps,
            1,
            Some(1),
        );

        forward_progress_to_sender(&sender, progress);

        assert_eq!(receiver.recv().expect("progress should be sent"), progress);
    }

    #[test]
    fn rejects_matrix_dimensions_that_exceed_lindera_limits() {
        let error = validate_lindera_matrix_dimensions(32_768, 1)
            .expect_err("matrix dimensions above i16::MAX must be rejected");

        assert!(matches!(
            error,
            LinderaEncodeError::UnsupportedMatrixDimensions {
                right_context_size: 32_768,
                left_context_size: 1,
                max_context_size: LINDERA_MAX_MATRIX_CONTEXT_SIZE,
            }
        ));
    }
}
