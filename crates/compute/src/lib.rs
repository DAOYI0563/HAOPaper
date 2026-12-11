use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use russh::{
    ChannelMsg, Disconnect, client,
    keys::{PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate, decode_secret_key},
};
use russh_sftp::{
    client::{Config as SftpConfig, SftpSession},
    protocol::{FileAttributes, OpenFlags},
};
use serde::{Deserialize, Serialize};
pub mod environment;
pub mod jobs;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

struct HostVerifier {
    expected: Option<PublicKey>,
    observed: Arc<Mutex<Option<String>>>,
}
impl client::Handler for HostVerifier {
    type Error = anyhow::Error;
    async fn check_server_key(&mut self, received: &PublicKeyOrCertificate) -> Result<bool> {
        let key = received.public_key();
        *self
            .observed
            .lock()
            .map_err(|_| anyhow::anyhow!("主机身份记录失败"))? = Some(key.to_openssh()?);
        Ok(self
            .expected
            .as_ref()
            .is_some_and(|expected| expected.key_data() == key.key_data()))
    }
}

pub struct NativeSsh {
    session: client::Handle<HostVerifier>,
    _jump: Option<client::Handle<HostVerifier>>,
    pub target: ComputeTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecResult {
    pub exit_code: u32,
    pub stdout: String,
    pub stderr: String,
}

impl NativeSsh {
    pub async fn probe_key(target: &ComputeTarget) -> Result<String> {
        let observed = Arc::new(Mutex::new(None));
        let handler = HostVerifier {
            expected: None,
            observed: observed.clone(),
        };
        let _ = tokio::time::timeout(
            Duration::from_secs(20),
            client::connect(
                Arc::new(client::Config::default()),
                (target.host.as_str(), target.port),
                handler,
            ),
        )
        .await;
        let result = observed
            .lock()
            .map_err(|_| anyhow::anyhow!("主机身份读取失败"))?
            .clone();
        result.context("未取得服务器公钥，请检查连接")
    }

    pub async fn connect(
        target: ComputeTarget,
        secret: &str,
        jump: Option<(ComputeTarget, String)>,
    ) -> Result<Self> {
        let config = Arc::new(client::Config {
            keepalive_interval: Some(Duration::from_secs(20)),
            keepalive_max: 3,
            ..Default::default()
        });
        let handler = verifier(&target)?;
        let mut jump_session = None;
        let mut session = if let Some((jump_target, jump_secret)) = jump {
            if jump_target.jump_target.is_some() {
                bail!("跳板机需要先解析成明确的单层连接配置");
            }
            let mut parent = tokio::time::timeout(
                Duration::from_secs(30),
                client::connect(
                    config.clone(),
                    (jump_target.host.as_str(), jump_target.port),
                    verifier(&jump_target)?,
                ),
            )
            .await??;
            authenticate(&mut parent, &jump_target, &jump_secret).await?;
            let channel = parent
                .channel_open_direct_tcpip(&target.host, target.port as u32, "127.0.0.1", 0)
                .await?;
            let session = tokio::time::timeout(
                Duration::from_secs(30),
                client::connect_stream(config, channel.into_stream(), handler),
            )
            .await??;
            jump_session = Some(parent);
            session
        } else {
            tokio::time::timeout(
                Duration::from_secs(30),
                client::connect(config, (target.host.as_str(), target.port), handler),
            )
            .await??
        };
        authenticate(&mut session, &target, secret).await?;
        Ok(Self {
            session,
            _jump: jump_session,
            target,
        })
    }

    pub async fn execute(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<Vec<u8>>,
        timeout_seconds: u64,
    ) -> Result<ExecResult> {
        let command = std::iter::once(program)
            .chain(args.iter().map(String::as_str))
            .map(shell_quote)
            .collect::<Result<Vec<_>>>()?
            .join(" ");
        self.execute_command(&command, stdin, timeout_seconds).await
    }

    async fn execute_command(
        &self,
        command: &str,
        stdin: Option<Vec<u8>>,
        timeout_seconds: u64,
    ) -> Result<ExecResult> {
        let execution = async {
            let mut channel = self.session.channel_open_session().await?;
            channel.exec(true, command).await?;
            if let Some(input) = stdin {
                channel.data(&input[..]).await?;
                channel.eof().await?;
            }
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let mut exit = None;
            while let Some(message) = channel.wait().await {
                match message {
                    ChannelMsg::Data { data } => {
                        if stdout.len() + data.len() > 32 * 1024 * 1024 {
                            bail!("远程命令输出过大，请使用文件传输读取日志");
                        }
                        stdout.extend_from_slice(&data);
                    }
                    ChannelMsg::ExtendedData { data, .. } => {
                        if stderr.len() + data.len() <= 4 * 1024 * 1024 {
                            stderr.extend_from_slice(&data);
                        }
                    }
                    ChannelMsg::ExitStatus { exit_status } => exit = Some(exit_status),
                    _ => {}
                }
            }
            Ok(ExecResult {
                exit_code: exit.context("远程命令未取得退出回执，结果需要核对")?,
                stdout: String::from_utf8_lossy(&stdout).into(),
                stderr: String::from_utf8_lossy(&stderr).into(),
            })
        };
        tokio::time::timeout(Duration::from_secs(timeout_seconds.max(1)), execution)
            .await
            .context("单次远程操作超时，不能据此判定已提交作业停止")?
    }

    pub async fn sftp(&self) -> Result<SftpSession> {
        let channel = self.session.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        Ok(SftpSession::new_with_config(channel.into_stream(), sftp_config()).await?)
    }

    pub async fn health(&self) -> Result<ComputeHealth> {
        let result=self.execute("sh",&["-c".into(),"uname -s; uname -m; id -un; printf '%s\\n' \"$HOME\"; getconf _NPROCESSORS_ONLN; awk '/MemAvailable:/ {print int($2/1024)}' /proc/meminfo; df -Pm . | awk 'NR==2 {print $4}'; command -v sbatch || true; command -v python3 || true; command -v uv || true; command -v matlab || true".into()],None,30).await?;
        if result.exit_code != 0 {
            bail!("目标检测失败：{}", result.stderr);
        }
        let lines = result.stdout.lines().collect::<Vec<_>>();
        if lines.len() < 7 || lines[0] != "Linux" {
            bail!("固定远程执行目标必须为 Linux");
        }
        if lines[2] != self.target.user {
            bail!("实际远程账户与目标配置不一致");
        }
        let gpu=self.execute("sh",&["-c".into(),"if command -v nvidia-smi >/dev/null 2>&1; then nvidia-smi --query-gpu=index,name,memory.total,memory.used,utilization.gpu --format=csv,noheader; fi".into()],None,20).await?;
        let mut runtimes = BTreeMap::new();
        for line in lines.iter().skip(7) {
            if line.ends_with("python3") {
                runtimes.insert("python".into(), (*line).into());
            }
            if line.ends_with("uv") {
                runtimes.insert("uv".into(), (*line).into());
            }
            if line.ends_with("matlab") {
                runtimes.insert("matlab".into(), (*line).into());
            }
        }
        let scheduler_available = lines.iter().any(|l| l.ends_with("sbatch"));
        if self.target.backend == "slurm" && !scheduler_available {
            bail!("目标配置为 Slurm，但当前账户找不到 sbatch");
        }
        Ok(ComputeHealth {
            target_id: self.target.id.clone(),
            os: lines[0].into(),
            architecture: lines[1].into(),
            account: lines[2].into(),
            home: lines[3].into(),
            cpu_count: lines[4].parse()?,
            memory_available_mb: lines[5].parse().ok(),
            disk_available_mb: lines[6].parse().ok(),
            gpu_status: gpu.stdout,
            scheduler_available,
            runtimes,
            runtime_profiles: vec![],
            checked_at: now(),
        })
    }

    pub async fn ensure_workdir_space(&self) -> Result<()> {
        self.ensure_space_at(&self.target.work_directory).await
    }

    async fn ensure_space_at(&self, path: &str) -> Result<()> {
        let result = self
            .execute(
                "df",
                &["-Pk".into(), "--".into(), path.into()],
                None,
                30,
            )
            .await
            .context("无法检查服务器工作目录磁盘空间")?;
        if result.exit_code != 0 {
            bail!("无法检查服务器工作目录磁盘空间：{}", result.stderr);
        }
        check_workdir_space(&result.stdout)
    }

    pub async fn ensure_project_root(&self) -> Result<()> {
        validate_remote_root(&self.target.work_directory)?;
        let result = self
            .execute(
                "mkdir",
                &["-p".into(), "--".into(), self.target.work_directory.clone()],
                None,
                30,
            )
            .await?;
        if result.exit_code != 0 {
            bail!("不能创建 HAOPaper 专属目录：{}", result.stderr);
        }
        let sftp = self.sftp().await?;
        let canonical = sftp.canonicalize(&self.target.work_directory).await?;
        if canonical.trim_end_matches('/') != self.target.work_directory.trim_end_matches('/') {
            bail!("计算目录通过符号链接指向其他位置，请绑定实际专属目录");
        }
        let owner_marker = format!("{}/.haopaper-managed", self.target.work_directory);
        if sftp.metadata(&owner_marker).await.is_err() {
            let mut f = sftp
                .open_with_flags(
                    owner_marker,
                    OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
                )
                .await?;
            f.write_all(b"HAOPaper managed research directory\n")
                .await?;
            f.shutdown().await?;
        }
        Ok(())
    }

    pub async fn upload_file(&self, local: &Path, relative: &str, resume: bool) -> Result<()> {
        relative_path(relative)?;
        let remote = format!(
            "{}/{}",
            self.target.work_directory.trim_end_matches('/'),
            relative
        );
        let parent = remote
            .rsplit_once('/')
            .context("远程目录无效")?
            .0
            .to_owned();
        let result = self
            .execute("mkdir", &["-p".into(), "--".into(), parent], None, 30)
            .await?;
        if result.exit_code != 0 {
            bail!("远程目录创建失败");
        }
        let sftp = self.sftp().await?;
        let temporary = format!("{remote}.partial");
        let mut input = tokio::fs::File::open(local).await?;
        let size = input.metadata().await?.len();
        if let Ok(meta) = sftp.symlink_metadata(&remote).await {
            if meta.is_symlink() {
                bail!("远程目标不能为符号链接");
            }
            if meta.len() == size {
                let mut existing = sftp.open(&remote).await?;
                if equal_prefix(&mut input, &mut existing, size).await? {
                    return Ok(());
                }
                bail!("远程正式文件内容与冻结版本不同，不覆盖历史版本");
            }
            bail!("远程正式文件已存在且大小不一致，不覆盖历史版本");
        }
        let offset = if resume {
            sftp.metadata(&temporary)
                .await
                .ok()
                .map(|m| m.len())
                .filter(|n| *n <= size)
                .unwrap_or(0)
        } else {
            0
        };
        if let Ok(meta) = sftp.symlink_metadata(&temporary).await {
            if meta.is_symlink() {
                bail!("上传临时路径不能是符号链接");
            }
        }
        if offset > 0 {
            let mut partial = sftp.open(&temporary).await?;
            if !equal_prefix(&mut input, &mut partial, offset).await? {
                bail!("上传断点内容不匹配，保留原临时文件供核对");
            }
        }
        let flags = OpenFlags::CREATE
            | OpenFlags::WRITE
            | if offset == 0 {
                OpenFlags::TRUNCATE
            } else {
                OpenFlags::empty()
            };
        let mut output = sftp.open_with_flags(&temporary, flags).await?;
        input.seek(std::io::SeekFrom::Start(offset)).await?;
        output.seek(std::io::SeekFrom::Start(offset)).await?;
        tokio::io::copy(&mut input, &mut output).await?;
        output.shutdown().await?;
        if sftp.metadata(&temporary).await?.len() != size {
            bail!("上传后的文件长度不一致");
        }
        sftp.rename(temporary, remote).await?;
        Ok(())
    }

    pub async fn upload_bytes(&self, bytes: &[u8], relative: &str) -> Result<()> {
        relative_path(relative)?;
        let remote = format!(
            "{}/{}",
            self.target.work_directory.trim_end_matches('/'),
            relative
        );
        let parent = remote.rsplit_once('/').context("路径无效")?.0.to_owned();
        let r = self
            .execute("mkdir", &["-p".into(), "--".into(), parent], None, 30)
            .await?;
        if r.exit_code != 0 {
            bail!("不能建立远程目录");
        }
        let sftp = self.sftp().await?;
        if let Ok(mut current) = sftp.open(&remote).await {
            let mut existing = vec![];
            current.read_to_end(&mut existing).await?;
            if existing == bytes {
                return Ok(());
            }
            bail!("冻结文件已存在且内容不同，需使用新的版本路径");
        }
        let temp = format!("{remote}.{}.partial", new_id());
        let mut file = sftp.create(&temp).await?;
        file.write_all(bytes).await?;
        file.shutdown().await?;
        sftp.rename(temp, remote).await?;
        Ok(())
    }

    pub async fn download_file(
        &self,
        relative: &str,
        local: &Path,
        expected_size: Option<u64>,
    ) -> Result<()> {
        relative_path(relative)?;
        let remote = format!(
            "{}/{}",
            self.target.work_directory.trim_end_matches('/'),
            relative
        );
        let sftp = self.sftp().await?;
        let metadata = sftp.symlink_metadata(&remote).await?;
        if !metadata.is_regular() {
            bail!("远程结果不是普通文件");
        }
        let size = metadata.len();
        if expected_size.is_some_and(|expected| expected != size) {
            bail!("远程结果大小与回执不一致");
        }
        if let Some(parent) = local.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        if let Ok(meta) = tokio::fs::metadata(local).await {
            if meta.len() == size {
                let mut existing = tokio::fs::File::open(local).await?;
                let mut source = sftp.open(&remote).await?;
                if equal_prefix(&mut existing, &mut source, size).await? {
                    return Ok(());
                }
                bail!("已取回的正式文件与远端结果不同，未覆盖原始材料");
            }
            bail!("本地已有结果大小不一致，不覆盖旧文件");
        }
        let temporary = local.with_extension("partial");
        let offset = tokio::fs::metadata(&temporary)
            .await
            .ok()
            .map(|m| m.len())
            .filter(|n| *n <= size)
            .unwrap_or(0);
        let mut input = sftp.open(&remote).await?;
        input.seek(std::io::SeekFrom::Start(offset)).await?;
        let mut output = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(&temporary)
            .await?;
        output.seek(std::io::SeekFrom::Start(offset)).await?;
        tokio::io::copy(&mut input, &mut output).await?;
        output.sync_all().await?;
        drop(output);
        if tokio::fs::metadata(&temporary).await?.len() != size {
            bail!("取回的结果文件不完整");
        }
        tokio::fs::rename(temporary, local).await?;
        Ok(())
    }

    pub async fn chmod_executable(&self, relative: &str) -> Result<()> {
        relative_path(relative)?;
        self.sftp()
            .await?
            .set_metadata(
                format!("{}/{}", self.target.work_directory, relative),
                FileAttributes {
                    permissions: Some(0o700),
                    ..Default::default()
                },
            )
            .await?;
        Ok(())
    }

    pub async fn close(&self) -> Result<()> {
        self.session
            .disconnect(
                Disconnect::ByApplication,
                "HAOPaper operation finished",
                "en",
            )
            .await?;
        Ok(())
    }
}

async fn equal_prefix<A: tokio::io::AsyncRead + Unpin, B: tokio::io::AsyncRead + Unpin>(
    a: &mut A,
    b: &mut B,
    mut bytes: u64,
) -> Result<bool> {
    let mut left = vec![0u8; 64 * 1024];
    let mut right = vec![0u8; 64 * 1024];
    while bytes > 0 {
        let n = bytes.min(left.len() as u64) as usize;
        a.read_exact(&mut left[..n]).await?;
        b.read_exact(&mut right[..n]).await?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
        bytes -= n as u64;
    }
    Ok(true)
}

fn verifier(target: &ComputeTarget) -> Result<HostVerifier> {
    let expected = PublicKey::from_openssh(
        target
            .known_host_key
            .as_deref()
            .context("服务器公钥尚未核验，请先探测并确认主机身份")?,
    )?;
    Ok(HostVerifier {
        expected: Some(expected),
        observed: Arc::new(Mutex::new(None)),
    })
}
async fn authenticate(
    session: &mut client::Handle<HostVerifier>,
    target: &ComputeTarget,
    secret: &str,
) -> Result<()> {
    let auth = match target.auth_method.as_str() {
        "key" => {
            let key = decode_secret_key(secret, None)
                .context("SSH 私钥无法读取（加密私钥须先配置解锁方式）")?;
            let hash = session.best_supported_rsa_hash().await?.flatten();
            session
                .authenticate_publickey(
                    &target.user,
                    PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                )
                .await?
        }
        "password" => session.authenticate_password(&target.user, secret).await?,
        _ => bail!("SSH 认证方式无效"),
    };
    if !auth.success() {
        bail!("SSH 认证失败");
    }
    Ok(())
}

fn sftp_config() -> SftpConfig {
    SftpConfig {
        request_timeout_secs: 90,
        ..Default::default()
    }
}

fn check_workdir_space(df: &str) -> Result<()> {
    const MIN_KIB: u64 = 20 * 1024 * 1024;
    let available: u64 = df
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(3))
        .context("无法解析服务器工作目录磁盘空间")?
        .parse()
        .context("无法解析服务器工作目录磁盘空间")?;
    if available < MIN_KIB {
        bail!(
            "服务器工作目录所在磁盘剩余 {:.2} GiB，不足 20 GiB",
            available as f64 / (1024.0 * 1024.0)
        );
    }
    Ok(())
}

#[cfg(test)]
mod disk_tests {
    use super::check_workdir_space;

    #[test]
    fn sftp_timeout_constant_exceeds_ten_second_default() {
        assert!(super::sftp_config().request_timeout_secs >= 90);
    }

    #[test]
    fn checks_actual_free_space_and_rejects_invalid_output() {
        let df = |n: u64| format!("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda 100 20 {n} 80% /home\n");
        assert!(check_workdir_space(&df(20 * 1024 * 1024)).is_ok());
        let error = check_workdir_space(&df(20 * 1024 * 1024 - 1)).unwrap_err();
        assert!(error.to_string().contains("不足 20 GiB"));
        assert!(check_workdir_space("invalid df output").is_err());
    }
}

pub fn shell_quote(value: &str) -> Result<String> {
    if value.contains('\0') {
        bail!("命令参数包含 NUL 字符");
    }
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}
pub fn validate_remote_root(root: &str) -> Result<()> {
    if !root.starts_with('/')
        || root
            .trim_end_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .count()
            < 3
        || root.contains("/../")
        || root.contains("/./")
        || root.contains('\\')
        || root.chars().any(char::is_control)
    {
        bail!("请使用明确归属本应用的 Linux 绝对目录");
    }
    Ok(())
}
