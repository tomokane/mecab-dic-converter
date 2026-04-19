//! Encoder stage helpers that turn resolved MeCab data into downstream dictionaries.

#[cfg(feature = "lindera-export")]
mod lindera;

#[cfg(feature = "vibrato-export")]
mod vibrato_rkyv;

#[cfg(feature = "lindera-export")]
pub use lindera::{
    LinderaEncodeError, LinderaEncodeProgress, LinderaEncodeProgressUnit, LinderaEncodeStage,
    LinderaEncoder,
};

#[cfg(feature = "vibrato-export")]
pub use vibrato_rkyv::{
    DEFAULT_ZSTD_COMPRESSION_LEVEL, VibratoRkyvEncodeError, VibratoRkyvEncodeProgress,
    VibratoRkyvEncodeProgressUnit, VibratoRkyvEncodeStage, VibratoRkyvEncoder,
};
