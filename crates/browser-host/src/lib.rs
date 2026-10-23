use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[cfg(windows)]
pub mod windows;
pub const HOST_NAME: &str = "com.haopaper.browser";
pub const MAX_FRAME: usize = 1024 * 1024;
pub const FIREFOX_ID: &str = "haopaper-browser@haopaper.local";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registration {
    pub desktop_executable: PathBuf,
    pub host_executable: PathBuf,
    pub chromium_ids: Vec<String>,
    pub firefox_ids: Vec<String>,
}
impl Registration {
    pub fn validate(&self) -> Result<()> {
        if !self.desktop_executable.is_file() || !self.host_executable.is_file() {
            bail!("桌面程序或浏览器连接组件缺失");
        }
        if self
            .chromium_ids
            .iter()
            .any(|id| id.len() != 32 || !id.bytes().all(|b| (b'a'..=b'p').contains(&b)))
        {
            bail!("Chromium 扩展标识无效");
        }
        if self
            .firefox_ids
            .iter()
            .any(|id| id.is_empty() || id.len() > 128 || id.chars().any(char::is_control))
        {
            bail!("Firefox 扩展标识无效");
        }
        Ok(())
    }
    pub fn caller(&self, args: &[String]) -> Result<String> {
        let first = args.first().context("浏览器没有提供扩展来源")?;
        if let Some(origin) = first.strip_prefix("chrome-extension://") {
            let id = origin.strip_suffix('/').unwrap_or(origin);
            if self.chromium_ids.iter().any(|allowed| allowed == id) {
                return Ok(id.into());
            }
        } else if let Some(id) = args.get(1) {
            if self.firefox_ids.contains(id) {
                return Ok(id.clone());
            }
        }
        bail!("扩展来源不在已注册的允许列表中")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeLocation {
    pub pipe_name: String,
    pub workspace_id: String,
    pub process_id: u32,
}

pub fn directory() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("HAOPAPER_BROWSER_CONFIG_DIR") {
        return Ok(path.into());
    }
    Ok(
        directories::ProjectDirs::from("com", "HAOPaper", "HAOPaper")
            .context("无法确定当前用户目录")?
            .data_local_dir()
            .join("browser"),
    )
}
pub fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_reader(std::io::BufReader::new(
        std::fs::File::open(path)?,
    ))?)
}
pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("连接配置目录无效")?)?;
    let temporary = path.with_extension(format!("{}.partial", haopaper_domain::new_id()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)?;
    serde_json::to_writer(&mut file, value)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    // Host readers retry an unavailable discovery file; it never carries credentials.
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(temporary, path)?;
    Ok(())
}

fn encode(value: &Value) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        bail!("浏览器消息超过协议单帧范围");
    }
    Ok(bytes)
}
fn frame_size(header: [u8; 4]) -> Result<usize> {
    let size = u32::from_le_bytes(header) as usize;
    if size == 0 || size > MAX_FRAME {
        bail!("浏览器消息长度无效");
    }
    Ok(size)
}
pub fn read_frame(reader: &mut impl Read) -> Result<Option<Value>> {
    let mut header = [0u8; 4];
    if reader.read(&mut header[..1])? == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut header[1..])?;
    let mut body = vec![0; frame_size(header)?];
    reader.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}
pub fn write_frame(writer: &mut impl Write, value: &Value) -> Result<()> {
    let bytes = encode(value)?;
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()?;
    Ok(())
}
pub async fn read_frame_async(reader: &mut (impl AsyncRead + Unpin)) -> Result<Option<Value>> {
    let mut header = [0u8; 4];
    if reader.read(&mut header[..1]).await? == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut header[1..]).await?;
    let mut bytes = vec![0; frame_size(header)?];
    reader.read_exact(&mut bytes).await?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}
pub async fn write_frame_async(
    writer: &mut (impl AsyncWrite + Unpin),
    value: &Value,
) -> Result<()> {
    let bytes = encode(value)?;
    writer
        .write_all(&(bytes.len() as u32).to_le_bytes())
        .await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}
