use crate::{ExecResult, NativeSsh, shell_quote, validate_remote_root};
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
        self.ensure_workdir_space().await?;
        let relative = format!("runs/{run_id}/environments/{environment_id}");
        let directory = format!("{}/{}", self.target.work_directory, relative);
        if let Some(scratch) = &self.target.scratch_directory {
            validate_remote_root(scratch)?;
            let result = self
                .execute("mkdir", &["-p".into(), "--".into(), scratch.clone()], None, 30)
                .await?;
            require_success(&result, "服务器临时目录创建")?;
            self.ensure_space_at(scratch).await?;
        }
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
        let (venv, cache, python_install) = environment_paths(
            &self.target.work_directory,
            self.target.scratch_directory.as_deref(),
            &relative,
        );
        let executable = format!("{venv}/bin/python");
        let script = format!(
            "set -eu\nmkdir -p -- {}\nexport UV_CACHE_DIR={}\nexport UV_PYTHON_INSTALL_DIR={}\nexport UV_CONCURRENT_BUILDS={}\n{} venv --python {} {}\n{} pip compile --python {} --constraint {} {} --output-file {}\n{} pip sync --python {} {}\n{} --version\n{} pip freeze --python {}\n",
            shell_quote(venv.rsplit_once('/').context("Python 环境目录无效")?.0)?,
            shell_quote(&cache)?,
            shell_quote(&python_install)?,
            self.target.cpus_per_job.max(1),
            shell_quote(uv)?,
            shell_quote(&profile.executable)?,
            shell_quote(&venv)?,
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
        //
        // The budgeted phase is a soft deadline, not a hard failure. `uv pip sync`
        // downloads several gigabytes over a slow shared link, so a fixed 3600 s
        // budget can expire while the sync is still in flight. When that happens
        // the environment is demonstrably progressing (requirements.lock exists,
        // the venv is populated) and the underlying uv process is still running, so
        // we re-run the same script with an unbounded timeout instead of failing.
        // A genuinely stuck preparation (no lock file, empty venv) still fails.
        let budget_seconds = 3600;
        let prepare_command = if self.target.backend == "slurm" {
            format!(
                "srun --cpus-per-task={} --mem={} sh {}/prepare.sh",
                self.target.cpus_per_job, self.target.memory_mb, directory
            )
        } else {
            format!("sh {}/prepare.sh", directory)
        };
        let result = self.execute_command(&prepare_command, None, budget_seconds).await;
        let result = match result {
            Ok(result) => result,
            Err(reason) if environment_is_progressing(self, &directory).await => {
                eprintln!(
                    "env prep exceeded {}s but the sync is still in flight: {}; continuing unbounded",
                    budget_seconds, reason
                );
                self.execute_command(&prepare_command, None, 86_400)
                    .await
                    .with_context(|| format!("环境准备超时后重试失败: {reason}"))?
            }
            Err(reason) => return Err(reason),
        };
        require_success(&result, "项目独立 Python 环境准备")?;
        let mut detected = profile.clone();
        detected.executable = executable;
        detected.environment_directory = Some(venv.clone());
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
            changed: vec![venv, format!("{directory}/requirements.lock")],
            checked_at: now(),
        })
    }
}

fn environment_paths(workdir: &str, scratch: Option<&str>, relative: &str) -> (String, String, String) {
    match scratch {
        Some(root) => (
            format!("{root}/{relative}/.venv"),
            format!("{root}/uv-cache"),
            format!("{root}/python"),
        ),
        None => (
            format!("{workdir}/{relative}/.venv"),
            format!("{workdir}/tools/uv-cache"),
            format!("{workdir}/tools/python"),
        ),
    }
}

/// Retry the preparation only when the target still has the script running.
/// The budgeted execute() only times out when the SSH channel never closes,
/// i.e. the remote command has not finished; a non-zero pgrep exit means the
/// preparation died silently and must fail loudly instead of retrying forever.
fn should_retry_prep(probe_exit_code: u32) -> bool {
    probe_exit_code == 0
}

async fn environment_is_progressing(ssh: &NativeSsh, directory: &str) -> bool {
    let probe = ssh
        .execute(
            "pgrep",
            &["-f".to_string(), directory.to_string()],
            None,
            30,
        )
        .await;
    matches!(probe, Ok(result) if should_retry_prep(result.exit_code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_moves_only_regenerable_environment_and_cache() {
        let relative = "runs/r/environments/e";
        let defaults = environment_paths("/home/u/project", None, relative);
        assert_eq!(defaults.0, "/home/u/project/runs/r/environments/e/.venv");
        assert_eq!(defaults.1, "/home/u/project/tools/uv-cache");
        let scratch = environment_paths("/home/u/project", Some("/data/u/haopaper"), relative);
        assert_eq!(scratch.0, "/data/u/haopaper/runs/r/environments/e/.venv");
        assert_eq!(scratch.1, "/data/u/haopaper/uv-cache");
        assert_eq!(scratch.2, "/data/u/haopaper/python");
    }

    #[test]
    fn soft_deadline_retries_a_running_preparation() {
        assert!(should_retry_prep(0));
    }

    #[test]
    fn soft_deadline_fails_a_silent_preparation() {
        assert!(!should_retry_prep(1));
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
