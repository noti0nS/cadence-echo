pub mod dsp;
#[cfg(feature = "desktop-io")]
pub mod wasapi;
pub mod wav;
pub mod wsola;
pub mod yin;

pub use dsp::*;
#[cfg(feature = "desktop-io")]
pub use wasapi::WasapiAudioBackend;
pub use wav::*;
pub use wsola::*;
pub use yin::*;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("resampler error: {0}")]
    Resample(String),
    #[error("wav error: {0}")]
    Wav(#[from] hound::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
