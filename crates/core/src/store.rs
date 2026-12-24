//! The core's store: one store of files, each saved under the SHA-256 of its content, with an
//! index in the panel database. Modules, Java, server software, pinned files, and the agent and
//! bridge shipped inside the core all live here, and agents fetch everything from it.

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use messages::agent::FileKind;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    pool: PgPool,
    http: reqwest::Client,
}

pub fn kind_name(k: FileKind) -> &'static str {
    match k {
        FileKind::File => "file",
        FileKind::Program => "program",
        FileKind::Zip => "zip",
        FileKind::TarGz => "tar_gz",
    }
}

pub fn kind_of(s: &str) -> FileKind {
    match s {
        "program" => FileKind::Program,
        "zip" => FileKind::Zip,
        "tar_gz" => FileKind::TarGz,
        _ => FileKind::File,
    }
}

/// The client for every download service, with a plain user agent that names no project.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("minecraft-network-core/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("an HTTP client")
}

impl Store {
    pub async fn open(data: &Path, pool: PgPool) -> Result<Store> {
        let dir = data.join("store");
        tokio::fs::create_dir_all(dir.join("tmp")).await?;
        Ok(Store {
            dir,
            pool,
            http: http_client(),
        })
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn path(&self, sha256: &str) -> PathBuf {
        self.dir.join(sha256)
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    pub fn has(&self, sha256: &str) -> bool {
        crate::modules::is_sha256(sha256) && self.path(sha256).is_file()
    }

    /// The kind and size of a stored file.
    pub async fn meta(&self, sha256: &str) -> Result<Option<(FileKind, u64)>> {
        let row: Option<(String, i64)> = sqlx::query_as("SELECT kind, size FROM files WHERE sha256 = $1")
            .bind(sha256)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|(k, s)| (kind_of(&k), s as u64)))
    }

    /// Moves a finished temporary file into the store under its fingerprint.
    pub async fn adopt(&self, tmp: &Path, sha256: &str, size: u64, kind: FileKind, origin: &str) -> Result<()> {
        let dest = self.path(sha256);
        if tmp != dest {
            if dest.exists() {
                let _ = tokio::fs::remove_file(tmp).await;
            } else {
                tokio::fs::rename(tmp, &dest).await?;
            }
        }
        self.index(sha256, size, kind, origin).await
    }

    /// Records a stored file in the index, also when it arrives once more: the cleanup spares young files.
    async fn index(&self, sha256: &str, size: u64, kind: FileKind, origin: &str) -> Result<()> {
        sqlx::query("INSERT INTO files (sha256, kind, size, origin) VALUES ($1, $2, $3, $4) ON CONFLICT (sha256) DO UPDATE SET kind = EXCLUDED.kind, created_at = now()")
            .bind(sha256)
            .bind(kind_name(kind))
            .bind(size as i64)
            .bind(origin)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Deletes a file and its place in the index.
    pub async fn delete(&self, sha256: &str) -> Result<()> {
        if let Err(e) = tokio::fs::remove_file(self.path(sha256)).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e).with_context(|| format!("cannot delete {sha256}"));
        }
        sqlx::query("DELETE FROM files WHERE sha256 = $1")
            .bind(sha256)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Stores bytes the core holds itself, such as the agent and the bridge it ships.
    pub async fn put_bytes(&self, data: &[u8], kind: FileKind, origin: &str) -> Result<String> {
        let sha = hex::encode(Sha256::digest(data));
        if self.has(&sha) {
            self.index(&sha, data.len() as u64, kind, origin).await?;
        } else {
            let tmp = self.tmp_dir().join(format!("put-{}", uuid::Uuid::new_v4()));
            tokio::fs::write(&tmp, data).await?;
            self.adopt(&tmp, &sha, data.len() as u64, kind, origin).await?;
        }
        Ok(sha)
    }

    /// Stores a file the core wrote, such as a prepared Paper folder.
    pub async fn put_file(&self, path: &Path, kind: FileKind, origin: &str) -> Result<String> {
        let (sha, size) = hash_file(path).await?;
        let tmp = self.tmp_dir().join(format!("put-{}", uuid::Uuid::new_v4()));
        tokio::fs::copy(path, &tmp).await?;
        self.adopt(&tmp, &sha, size, kind, origin).await?;
        Ok(sha)
    }

    /// Downloads a file into the store. With an expected fingerprint, anything else is refused.
    pub async fn download(&self, url: &str, expected: Option<&str>, kind: FileKind, max: u64) -> Result<String> {
        if let Some(sha) = expected
            && self.has(sha)
        {
            return Ok(sha.to_string());
        }
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .with_context(|| format!("cannot reach {url}"))?;
        if !resp.status().is_success() {
            bail!("{url} answered {}", resp.status());
        }
        if resp.content_length().is_some_and(|n| n > max) {
            bail!("{url} is larger than {} MB", max >> 20);
        }
        let tmp = self.tmp_dir().join(format!("dl-{}", uuid::Uuid::new_v4()));
        let result = async {
            let mut out = tokio::fs::File::create(&tmp).await?;
            let mut hasher = Sha256::new();
            let mut size = 0u64;
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.with_context(|| format!("the download from {url} broke off"))?;
                size += chunk.len() as u64;
                if size > max {
                    bail!("{url} is larger than {} MB", max >> 20);
                }
                hasher.update(&chunk);
                out.write_all(&chunk).await?;
            }
            out.sync_all().await?;
            let sha = hex::encode(hasher.finalize());
            if let Some(want) = expected
                && want != sha
            {
                bail!("{url} has the SHA-256 {sha}, not the pinned {want}");
            }
            self.adopt(&tmp, &sha, size, kind, url).await?;
            Ok(sha)
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        result
    }
}

/// The SHA-256 and size of a file.
pub async fn hash_file(path: &Path) -> Result<(String, u64)> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<(String, u64)> {
        let mut f = std::fs::File::open(&path)?;
        let mut h = Sha256::new();
        let size = std::io::copy(&mut f, &mut h)?;
        Ok((hex::encode(h.finalize()), size))
    })
    .await?
}
