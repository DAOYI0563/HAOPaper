use crate::{ExecResult, NativeSsh, shell_quote};
use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedEnvironment {
    pub profile: RuntimeProfile,
    pub dependencies: Vec<String>,
    pub dependency_snapshot: String,
    pub setup_directory: String,
    pub changed: Vec<String>,
    pub checked_at: String,
}

impl NativeSsh {
    pub async fn inspect_runtime(&self, profile: &RuntimeProfile) -> Result<RuntimeProfile> {
        let mut detected = profile.clone();
        detected.checked_at = Some(now());
        detected.ready = false;
        if profile.language == "python" {
            let result = self
                .execute(&profile.executable, &["--version".into()], None, 30)
                .await?;
            require_success(&result, "Python 运行时检测")?;
            detected.version = Some(result.stdout.trim().to_owned());
            let uv = profile
                .uv_executable
                .as_deref()
                .context("未配置目标的 uv 路径")?;
            let uv_result = self.execute(uv, &["--version".into()], None, 30).await?;
            require_success(&uv_result, "uv 运行时检测")?;
            detected.uv_version = Some(uv_result.stdout.trim().to_owned());
            detected.ready = true;
        } else if profile.language == "matlab" {
            let toolboxes = profile
                .required_toolboxes
                .iter()
                .map(|s| format!("'{}'", s.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(",");
            let script = format!(
                "fprintf('HAOPAPER_VERSION:%s\\n',version); assert(license('test','MATLAB'),'MATLAB license unavailable'); required={{{toolboxes}}}; toolbox_versions=ver; installed={{toolbox_versions.Name}}; for k=1:numel(required), assert(any(strcmp(installed,required{{k}})),['Missing toolbox: ' required{{k}}]); end; fprintf('HAOPAPER_READY\\n');"
            );
            let result = self
                .execute(&profile.executable, &["-batch".into(), script], None, 180)
                .await?;
            require_success(&result, "MATLAB 工具箱与许可检测")?;
            if !result.stdout.contains("HAOPAPER_READY") {
                bail!("MATLAB 非交互能力未通过");
            }
            detected.version = result
                .stdout
                .lines()
                .find_map(|line| line.strip_prefix("HAOPAPER_VERSION:").map(Into::into));
            detected.ready = true;
        } else {
            bail!("执行环境的语言配置无效");
        }
        detected.reason = None;
        Ok(detected)
    }

    pub async fn prepare_environment(
        &self,
        run_id: &str,
        environment_id: &str,
        profile: &RuntimeProfile,
        dependencies: &[String],
    ) -> Result<PreparedEnvironment> {
        stable_id(run_id)?;
        stable_id(environment_id)?;
        self.ensure_project_root().await?;
        let relative = format!("runs/{run_id}/environments/{environment_id}");
        let directory = format!("{}/{}", self.target.work_directory, relative);
        if profile.language == "matlab" {
            let detected = self.inspect_runtime(profile).await?;
            let snapshot = serde_json::to_string(&detected)?;
            self.upload_bytes(snapshot.as_bytes(), &format!("{relative}/runtime.json"))
                .await?;
            return Ok(PreparedEnvironment {
                profile: detected,
                dependencies: dependencies.to_vec(),
                dependency_snapshot: snapshot,
                setup_directory: directory,
                changed: vec![],
                checked_at: now(),
            });
        }
        if profile.language != "python" {
            bail!("只支持 Python 和 MATLAB 环境");
        }
        for dependency in dependencies {
            if dependency.trim().is_empty()
                || dependency.starts_with('-')
                || dependency.chars().any(char::is_control)
                || dependency.contains("://")
                || dependency.contains('@')
                || dependency.contains('/')
                || dependency.contains('\\')
            {
                bail!("依赖项必须是明确的 Python 包规格，不能包含命令选项、目录或带凭据 URL");
            }
        }
        let uv = profile
            .uv_executable
            .as_deref()
            .context("未配置目标的 uv 路径")?;
        let probe = self.execute(uv, &["--version".into()], None, 30).await?;
        require_success(&probe, "uv 检测")?;
        let uv_version = probe.stdout.trim().to_owned();
        let requirements = dependencies.join("\n");
        self.upload_bytes(
            requirements.as_bytes(),
            &format!("{relative}/requirements.in"),
        )
        .await?;
        // shortcut: pinned for CUDA 12.4 driver, derive from nvidia-smi when targets differ
        // PyTorch >= 2.9 ships CUDA 13 wheels, which need a 580+ driver; the
        // shared lab driver is 550 (CUDA 12.4), so pin the matching CUDA 12.4 line.
        self.upload_bytes(
            b"torch==2.5.1\n",
            &format!("{relative}/constraints.txt"),
        )
        .await?;
        let executable = format!("{directory}/.venv/bin/python");
        let script = format!(
            "set -eu\nexport UV_CACHE_DIR={}\nexport UV_PYTHON_INSTALL_DIR={}\nexport UV_CONCURRENT_BUILDS={}\n{} venv --python {} {}\n{} pip compile --python {} --constraint {} {} --output-file {}\n{} pip sync --python {} {}\n{} --version\n{} pip freeze --python {}\n",
            shell_quote(&format!("{}/tools/uv-cache", self.target.work_directory))?,
            shell_quote(&format!("{}/tools/python", self.target.work_directory))?,
            self.target.cpus_per_job.max(1),
            shell_quote(uv)?,
            shell_quote(&profile.executable)?,
            shell_quote(&format!("{directory}/.venv"))?,
            shell_quote(uv)?,
            shell_quote(&executable)?,
            shell_quote(&format!("{directory}/constraints.txt"))?,
            shell_quote(&format!("{directory}/requirements.in"))?,
            shell_quote(&format!("{directory}/requirements.lock"))?,
            shell_quote(uv)?,
            shell_quote(&executable)?,
            shell_quote(&format!("{directory}/requirements.lock"))?,
            shell_quote(&executable)?,
            shell_quote(uv)?,
            shell_quote(&executable)?
        );
        self.upload_bytes(script.as_bytes(), &format!("{relative}/prepare.sh"))
            .await?;
        // Preparation runs in its own user directory; previous job environments are untouched.
        let result = if self.target.backend == "slurm" {
            self.execute(
                "srun",
                &[
                    "--cpus-per-task".into(),
                    self.target.cpus_per_job.to_string(),
                    "--mem".into(),
                    self.target.memory_mb.to_string(),
                    "sh".into(),
                    format!("{directory}/prepare.sh"),
                ],
                None,
                3600,
            )
            .await?
        } else {
            self.execute("sh", &[format!("{directory}/prepare.sh")], None, 3600)
                .await?
        };
        require_success(&result, "项目独立 Python 环境准备")?;
        let mut detected = profile.clone();
        detected.executable = executable;
        detected.environment_directory = Some(format!("{directory}/.venv"));
        detected.uv_version = Some(uv_version);
        detected.version = result
            .stdout
            .lines()
            .find(|l| l.starts_with("Python "))
            .map(Into::into);
        detected.checked_at = Some(now());
        detected.ready = detected.version.is_some();
        detected.reason = None;
        if !detected.ready {
            bail!("环境安装返回成功但实际 Python 版本未取得");
        }
        let snapshot = self
            .execute("cat", &[format!("{directory}/requirements.lock")], None, 30)
            .await?;
        require_success(&snapshot, "依赖快照读取")?;
        Ok(PreparedEnvironment {
            profile: detected,
            dependencies: dependencies.to_vec(),
            dependency_snapshot: if snapshot.stdout.trim().is_empty() {
                "No third-party dependencies".into()
            } else {
                snapshot.stdout
            },
            setup_directory: directory.clone(),
            changed: vec![
                format!("{directory}/.venv"),
                format!("{directory}/requirements.lock"),
            ],
            checked_at: now(),
        })
    }
}

fn require_success(result: &ExecResult, operation: &str) -> Result<()> {
    if result.exit_code != 0 {
        bail!(
            "{operation}失败（exit {}）：{}",
            result.exit_code,
            result.stderr
        );
    }
    Ok(())
}
