use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use crate::TtsError;
use crate::manifest::{ModelArtifact, REQUIRED_ARTIFACTS};

pub type DownloadProgressCb = Arc<dyn Fn(&str, u64, u64) + Send + Sync>;

pub async fn download_all_models(
    models_dir: &Path,
    on_progress: DownloadProgressCb,
) -> Result<(), TtsError> {
    std::fs::create_dir_all(models_dir)?;
    let client = reqwest::Client::builder()
        .user_agent("cadence-echo/0.1")
        .build()?;

    for artifact in REQUIRED_ARTIFACTS {
        download_artifact(&client, models_dir, &artifact, &on_progress).await?;
    }
    Ok(())
}

pub async fn download_artifact(
    client: &reqwest::Client,
    models_dir: &Path,
    artifact: &ModelArtifact,
    on_progress: &DownloadProgressCb,
) -> Result<(), TtsError> {
    let dest = models_dir.join(artifact.filename);
    let part = models_dir.join(format!("{}.part", artifact.filename));

    let resp = client.get(artifact.url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(artifact.expected_size_bytes);

    let mut file = std::fs::File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res?;
        file.write_all(&chunk)?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        on_progress(artifact.filename, downloaded, total);
    }
    file.flush()?;
    drop(file);

    let actual_hex = format!("{:x}", hasher.finalize());
    if let Some(expected_hex) = artifact.sha256_hex {
        if !actual_hex.eq_ignore_ascii_case(expected_hex) {
            let _ = std::fs::remove_file(&part);
            return Err(TtsError::ChecksumMismatch {
                file: artifact.filename.to_string(),
                expected: expected_hex.to_string(),
                actual: actual_hex,
            });
        }
    }

    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&part, &dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn downloads_verifies_sha256_and_renames_atomically() {
        let payload = b"kokoro-mock-model-bytes-1234567890";
        let mut h = Sha256::new();
        h.update(payload);
        let expected_sha = format!("{:x}", h.finalize());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = payload.to_vec();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            }
        });

        let dir = std::env::temp_dir().join("cadence_dl_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let url: &'static str = Box::leak(format!("http://{addr}/model.bin").into_boxed_str());
        let sha: &'static str = Box::leak(expected_sha.into_boxed_str());
        let artifact = ModelArtifact {
            filename: "model.bin",
            url,
            expected_size_bytes: payload.len() as u64,
            sha256_hex: Some(sha),
        };
        let client = reqwest::Client::new();
        let cb: DownloadProgressCb = Arc::new(|_, _, _| {});
        download_artifact(&client, &dir, &artifact, &cb).await.unwrap();

        let saved = std::fs::read(dir.join("model.bin")).unwrap();
        assert_eq!(saved, payload);
        assert!(!dir.join("model.bin.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
