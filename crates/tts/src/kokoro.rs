use ort::environment::Environment;
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::Tensor;
use std::path::Path;
use std::sync::Mutex;

use crate::TtsError;

pub struct KokoroRunner {
    _env: Environment,
    session: Mutex<Session>,
    tokens_input_name: String,
    has_duration_output: bool,
}

impl KokoroRunner {
    pub fn load(model_path: &Path) -> Result<Self, TtsError> {
        let env = ort::init()
            .with_name("cadence-echo")
            .build()
            .map_err(|e| TtsError::Onnx(e.to_string()))?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().min(4))
            .unwrap_or(2);
        let session = Session::builder(&env)
            .map_err(|e| TtsError::Onnx(e.to_string()))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| TtsError::Onnx(e.to_string()))?
            .with_intra_threads(threads)
            .map_err(|e| TtsError::Onnx(e.to_string()))?
            .commit_from_file(model_path)
            .map_err(|e| TtsError::Onnx(e.to_string()))?;

        let tokens_input_name = if session.inputs().iter().any(|i| i.name() == "input_ids") {
            "input_ids".to_string()
        } else {
            "tokens".to_string()
        };
        let has_duration_output = session
            .outputs()
            .iter()
            .any(|o| o.name() == "duration" || o.name() == "pred_dur");

        Ok(Self {
            _env: env,
            session: Mutex::new(session),
            tokens_input_name,
            has_duration_output,
        })
    }

    /// Synthesize a single <= 510-token chunk into mono 24 kHz float32 PCM + optional token durations.
    pub fn synthesize_chunk(
        &self,
        tokens: &[i64],
        style: &[f32; 256],
        speed: f32,
    ) -> Result<(Vec<f32>, Option<Vec<f32>>), TtsError> {
        let mut padded = Vec::with_capacity(tokens.len() + 2);
        padded.push(0i64);
        padded.extend_from_slice(tokens);
        padded.push(0i64);

        let seq_len = padded.len();
        let input_ids = Tensor::from_array(([1usize, seq_len], padded))
            .map_err(|e| TtsError::Onnx(e.to_string()))?;
        let style_tensor = Tensor::from_array(([1usize, 256usize], style.to_vec()))
            .map_err(|e| TtsError::Onnx(e.to_string()))?;
        let speed_tensor = Tensor::from_array(([1usize], vec![speed]))
            .map_err(|e| TtsError::Onnx(e.to_string()))?;

        let mut sess = self
            .session
            .lock()
            .map_err(|_| TtsError::Onnx("kokoro session mutex poisoned".into()))?;

        let outputs = sess
            .run(ort::inputs![
                self.tokens_input_name.as_str() => input_ids,
                "style" => style_tensor,
                "speed" => speed_tensor,
            ])
            .map_err(|e| TtsError::Onnx(e.to_string()))?;

        let (_, audio_slice) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| TtsError::Onnx(e.to_string()))?;
        let audio: Vec<f32> = audio_slice.iter().map(|&x| x.clamp(-1.0, 1.0)).collect();

        let durations = if self.has_duration_output && outputs.len() > 1 {
            if let Ok((_, d_f32)) = outputs[1].try_extract_tensor::<f32>() {
                Some(d_f32.to_vec())
            } else if let Ok((_, d_i64)) = outputs[1].try_extract_tensor::<i64>() {
                Some(d_i64.iter().map(|&v| v as f32).collect())
            } else {
                None
            }
        } else {
            None
        };

        Ok((audio, durations))
    }
}
