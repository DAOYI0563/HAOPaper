use anyhow::{Context, Result, bail};
use fs2::FileExt;
use haopaper_domain::*;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}
fn run() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let command = args.get(1).context("需要操作命令")?;
    if command == "version" {
        println!(
            "{{\"contract_version\":{},\"runner_protocol\":5,\"version\":\"{}\"}}",
            CONTRACT_VERSION,
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let parameter = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .cloned()
            .context(format!("缺少参数 {key}"))
    };
    let root = fs::canonicalize(parameter("--root")?)?;
    if !root.join(".haopaper-managed").is_file() {
        bail!("目标不是 HAOPaper 管理目录");
    }
    let run_id = parameter("--run")?;
    stable_id(&run_id)?;
    let run_dir = root.join("runs").join(&run_id);
    fs::create_dir_all(&run_dir)?;
    if command == "claim" {
        let owner = JobOwner {
            run_id,
            instance_id: parameter("--instance")?,
            generation: parameter("--generation")?.parse()?,
        };
        let _lock = lock(&run_dir.join("ownership.lock"))?;
        let current = read_json::<JobOwner>(&run_dir.join("owner.json")).ok();
        if let Some(current) = current {
            if current.instance_id != owner.instance_id || current.generation != owner.generation {
                bail!("远端运行已有其他控制者，需要显式移交");
            }
        } else {
            write_json(&run_dir.join("owner.json"), &owner)?;
        }
        println!("{}", serde_json::to_string(&owner)?);
        return Ok(());
    }
    if command == "handoff" {
        let _lock = lock(&run_dir.join("ownership.lock"))?;
        let previous_generation = parameter("--generation")?.parse::<u64>()?;
        let next_instance = parameter("--to-instance")?;
        let previous_instance = parameter("--instance")?;
        let current = if run_dir.join("owner.json").exists() {
            read_json::<JobOwner>(&run_dir.join("owner.json"))?
        } else {
            JobOwner {
                run_id: run_id.clone(),
                instance_id: previous_instance.clone(),
                generation: previous_generation,
            }
        };
        // A lost handoff response is reconciled rather than incrementing twice.
        if current.instance_id == next_instance && current.generation == previous_generation + 1 {
            print_json(&current)?;
            return Ok(());
        }
        if current.instance_id != previous_instance || current.generation != previous_generation {
            bail!("只有当前控制代次可以移交");
        }
        let next = JobOwner {
            run_id,
            instance_id: next_instance,
            generation: current.generation + 1,
        };
        write_json(&run_dir.join("owner.json"), &next)?;
        println!("{}", serde_json::to_string(&next)?);
        return Ok(());
    }
    let manifest_id = parameter("--manifest")?;
    stable_id(&manifest_id)?;
    let shard_id = parameter("--shard")?;
    stable_id(&shard_id)?;
    let manifest_dir = run_dir.join("simulations").join(&manifest_id);
    let manifest: SimulationManifest = read_json(&manifest_dir.join("manifest.json"))?;
    manifest.validate()?;
    if manifest.run_id != run_id || manifest.id != manifest_id {
        bail!("Manifest 与运行身份不一致");
    }
    let shard = manifest
        .shards
        .iter()
        .find(|s| s.id == shard_id)
        .context("Manifest 中没有此分片")?;
    let job_dir = manifest_dir.join("jobs").join(&shard_id);
    fs::create_dir_all(&job_dir)?;
    match command.as_str() {
        "submit" => {
            let _ownership = lock(&run_dir.join("ownership.lock"))?;
            let caller = if args.iter().any(|a| a == "--instance") {
                JobOwner {
                    run_id: run_id.clone(),
                    instance_id: parameter("--instance")?,
                    generation: parameter("--generation")?.parse()?,
                }
            } else {
                manifest.owner.clone()
            };
            check_owner(&run_dir, &caller)?;
            let _guard = lock(&job_dir.join("job.lock"))?;
            if job_dir.join("receipt.json").exists() {
                print_json(&query(&job_dir, &manifest, shard)?)?;
                return Ok(());
            }
            let backend = parameter("--backend")?;
            if !["direct", "slurm"].contains(&backend.as_str()) {
                bail!("未知作业后端");
            }
            let mut receipt = initial_receipt(&manifest, shard, &backend, &job_dir)?;
            receipt.owner = caller;
            write_json(&job_dir.join("receipt.json"), &receipt)?;
            let executable = std::env::current_exe()?;
            if backend == "direct" {
                let mut worker = Command::new(&executable);
                worker.args([
                    "supervise",
                    "--root",
                    root.to_str().context("根目录编码无效")?,
                    "--run",
                    &run_id,
                    "--manifest",
                    &manifest_id,
                    "--shard",
                    &shard_id,
                ]);
                worker
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::from(File::create(job_dir.join("runner.stderr"))?));
                detach(&mut worker);
                worker
                    .spawn()
                    .context("作业监督进程未能启动；回执保留为未核实")?;
            } else {
                let script = job_dir.join("slurm.sh");
                let line = format!(
                    "#!/bin/sh\nexec {} supervise --root {} --run {} --manifest {} --shard {}\n",
                    quote(executable.to_str().context("程序路径无效")?),
                    quote(root.to_str().context("根目录无效")?),
                    quote(&run_id),
                    quote(&manifest_id),
                    quote(&shard_id)
                );
                fs::write(&script, line)?;
                let output = Command::new("sbatch")
                    .args([
                        "--parsable",
                        "--job-name",
                        &format!("haopaper-{shard_id}"),
                        "--cpus-per-task",
                        &manifest.cpu.to_string(),
                        "--mem",
                        &manifest.memory_mb.to_string(),
                        "--output",
                        job_dir.join("slurm.out").to_str().unwrap(),
                        "--error",
                        job_dir.join("slurm.err").to_str().unwrap(),
                    ])
                    .arg(script)
                    .output()?;
                if !output.status.success() {
                    bail!(
                        "Slurm 提交未确认：{}",
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                let job = String::from_utf8(output.stdout)?
                    .trim()
                    .split(';')
                    .next()
                    .context("Slurm 回执为空")?
                    .to_owned();
                if !job.chars().all(|c| c.is_ascii_digit()) {
                    bail!("Slurm 返回了无效作业标识");
                }
                let mut saved = read_json::<JobReceipt>(&job_dir.join("receipt.json"))?;
                saved.scheduler_id = Some(job);
                if saved.state == JobStatus::Submitted {
                    saved.state = JobStatus::Queued;
                }
                write_json(&job_dir.join("receipt.json"), &saved)?;
            }
            print_json(&read_json::<JobReceipt>(&job_dir.join("receipt.json"))?)?;
        }
        "query" => print_json(&query(&job_dir, &manifest, shard)?)?,
        "cancel" => {
            let _ownership = lock(&run_dir.join("ownership.lock"))?;
            let caller = JobOwner {
                run_id: run_id.clone(),
                instance_id: parameter("--instance")?,
                generation: parameter("--generation")?.parse()?,
            };
            check_owner(&run_dir, &caller)?;
            let receipt = query(&job_dir, &manifest, shard)?;
            if matches!(
                receipt.state,
                JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
            ) {
                print_json(&receipt)?;
                return Ok(());
            }
            if receipt.state == JobStatus::Unknown {
                bail!("作业执行身份尚未核实，不按孤立 PID 取消");
            }
            File::create(job_dir.join("cancel.request"))?.sync_all()?;
            if receipt.backend == "slurm" {
                let id = receipt.scheduler_id.context("Slurm 作业标识待核对")?;
                let output = Command::new("scancel").arg(id).output()?;
                if !output.status.success() {
                    bail!("Slurm 取消未确认");
                }
            }
            print_json(&serde_json::json!({"state":"cancel_requested","shard_id":shard_id}))?;
        }
        "supervise" => supervise(&manifest_dir, &job_dir, &manifest, shard)?,
        _ => bail!("不支持的作业操作"),
    }
    Ok(())
}

fn initial_receipt(
    m: &SimulationManifest,
    s: &SimulationShard,
    backend: &str,
    dir: &Path,
) -> Result<JobReceipt> {
    Ok(JobReceipt {
        contract_version: CONTRACT_VERSION,
        manifest_id: m.id.clone(),
        run_id: m.run_id.clone(),
        attempt_id: m.attempt_id.clone(),
        shard_id: s.id.clone(),
        owner: m.owner.clone(),
        backend: backend.into(),
        scheduler_id: None,
        state: JobStatus::Submitted,
        supervisor_pid: None,
        process_pid: None,
        process_start: None,
        boot_id: boot_id()?,
        submitted_at: now(),
        started_at: None,
        finished_at: None,
        heartbeat_at: now(),
        exit_code: None,
        elapsed_seconds: 0.0,
        error: None,
        output_directory: dir.join("outputs").to_string_lossy().into(),
        artifacts: vec![],
    })
}

/// The unit-test entrypoint has a plain exit-code contract and does not read
/// `--config`; the config path is still exported through HAOPAPER_CONFIG.
/// Only simulation shards receive the config argument.
fn python_script_args(
    shard: &SimulationShard,
    entry: &Path,
    config: &Path,
) -> Vec<std::ffi::OsString> {
    let mut args = vec![entry.as_os_str().to_os_string()];
    if shard.experiment_id != "unit_tests" {
        args.push("--config".into());
        args.push(config.as_os_str().to_os_string());
    }
    args
}

/// A failed shard must carry enough stderr for the code-revision loop to fix
/// the actual defect; the tail is bounded so receipts stay small.
fn failure_error(job_dir: &Path, code: Option<i32>) -> String {
    const LIMIT: usize = 1600;
    let mut text = fs::read_to_string(job_dir.join("stderr.log")).unwrap_or_default();
    if text.len() > LIMIT {
        let mut cut = text.len() - LIMIT;
        while cut < text.len() && !text.is_char_boundary(cut) {
            cut += 1;
        }
        text = text[cut..].to_string();
    }
    let text = text.trim();
    let code = code
        .map(|value| value.to_string())
        .unwrap_or_else(|| "未知".into());
    if text.is_empty() {
        format!("退出码 {code}")
    } else {
        format!("退出码 {code}：{text}")
    }
}

fn validate_result_outputs(
    output: &Path,
    manifest: &SimulationManifest,
    shard: &SimulationShard,
    result: &ShardResult,
) -> Result<()> {
    for path in &result.files {
        checked_file(output, path).map_err(|error| anyhow::anyhow!("{path}: {error}"))?;
    }
    // Smoke is a minimal self-check: it must report the frozen metric
    // structure, but not the full formal output set (figures/tables).
    if shard.experiment_id != "smoke" {
        for path in &manifest.expected_outputs {
            checked_file(output, path).or_else(|error| {
                // 模型把图写进 figures/ 是提示词教出来的默认写法（harness 只建
                // figures/），而计划冻结的是 plots/。同名文件互换位置即可，
                // 不要求模型逐轮猜目录名。
                let swapped = path
                    .strip_prefix("plots/")
                    .map(|rest| format!("figures/{rest}"))
                    .or_else(|| path.strip_prefix("figures/").map(|rest| format!("plots/{rest}")));
                match swapped {
                    Some(other) => checked_file(output, &other),
                    None => Err(anyhow::anyhow!("{error}")),
                }
            })
            .map_err(|error| anyhow::anyhow!("{path}: {error}"))?;
        }
    }
    Ok(())
}

fn supervise(
    manifest_dir: &Path,
    job_dir: &Path,
    m: &SimulationManifest,
    s: &SimulationShard,
) -> Result<()> {
    let _guard = lock(&job_dir.join("supervisor.lock"))?;
    let mut receipt: JobReceipt = read_json(&job_dir.join("receipt.json"))?;
    if !matches!(receipt.state, JobStatus::Submitted | JobStatus::Queued) {
        bail!("分片已启动或终止，不能重复执行");
    }
    let output = job_dir.join("outputs");
    fs::create_dir_all(&output)?;
    let config = serde_json::json!({"schema_version":m.result_schema,"run_id":m.run_id,"attempt_id":m.attempt_id,"shard_id":s.id,"seed":s.seed,"parameters":s.parameters,"experiment_id":s.experiment_id,"baseline":s.baseline,"output_directory":output,"purpose":m.purpose,"metrics":m.metrics,"expected_outputs":m.expected_outputs,"smoke":s.experiment_id=="smoke","device":m.gpu_devices.join(",")});
    let config_path = job_dir.join("config.json");
    write_json(&config_path, &config)?;
    let entry = checked_file(
        &manifest_dir.join("code"),
        if s.experiment_id == "unit_tests" {
            &m.test_entrypoint
        } else {
            &m.entrypoint
        },
    )?;
    let mut child = Command::new(&m.executable);
    child
        .current_dir(manifest_dir.join("code"))
        .env("HAOPAPER_CONFIG", &config_path)
        .env("HAOPAPER_OUTPUT", &output)
        .env("OMP_NUM_THREADS", m.cpu.to_string())
        .env("MKL_NUM_THREADS", m.cpu.to_string())
        .env("OPENBLAS_NUM_THREADS", m.cpu.to_string())
        .env("CUDA_VISIBLE_DEVICES", m.gpu_devices.join(","));
    if m.language == "python" {
        for arg in python_script_args(s, &entry, &config_path) {
            child.arg(arg);
        }
    } else {
        let script = format!("run('{}')", entry.to_string_lossy().replace('\'', "''"));
        child.arg("-batch").arg(script);
    }
    child
        .stdin(Stdio::null())
        .stdout(Stdio::from(File::create(job_dir.join("stdout.log"))?))
        .stderr(Stdio::from(File::create(job_dir.join("stderr.log"))?));
    new_process_group(&mut child);
    let mut child = match child.spawn() {
        Ok(child) => child,
        Err(error) => {
            receipt.state = JobStatus::Failed;
            receipt.error = Some(error.to_string());
            receipt.finished_at = Some(now());
            write_json(&job_dir.join("receipt.json"), &receipt)?;
            return Ok(());
        }
    };
    let start = Instant::now();
    receipt.state = JobStatus::Running;
    receipt.supervisor_pid = Some(std::process::id());
    receipt.process_pid = Some(child.id());
    receipt.process_start = process_start(child.id());
    receipt.started_at = Some(now());
    if let Ok(id) = std::env::var("SLURM_JOB_ID") {
        receipt.scheduler_id = Some(id);
    }
    write_json(&job_dir.join("receipt.json"), &receipt)?;
    let mut cancelled = false;
    let mut cancel_started = None;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if job_dir.join("cancel.request").exists() && !cancelled {
            kill_owned_group(&mut child)?;
            cancelled = true;
            cancel_started = Some(Instant::now());
        }
        if cancel_started.is_some_and(|t: Instant| t.elapsed() > Duration::from_secs(10)) {
            kill_owned_group_force(&mut child)?;
        }
        receipt.heartbeat_at = now();
        receipt.elapsed_seconds = start.elapsed().as_secs_f64();
        write_json(&job_dir.join("receipt.json"), &receipt)?;
        std::thread::sleep(Duration::from_secs(m.heartbeat_seconds.clamp(1, 10)));
    };
    receipt.finished_at = Some(now());
    receipt.heartbeat_at = now();
    receipt.elapsed_seconds = start.elapsed().as_secs_f64();
    receipt.exit_code = status.code();
    receipt.state = if cancelled {
        JobStatus::Cancelled
    } else if status.success() {
        JobStatus::Succeeded
    } else {
        JobStatus::Failed
    };
    if receipt.state == JobStatus::Failed {
        receipt.error = Some(failure_error(&job_dir, status.code()));
    }
    if receipt.state == JobStatus::Succeeded && s.experiment_id != "unit_tests" {
        let validation = (|| -> Result<()> {
            let result: ShardResult = read_json(&output.join("result.json"))?;
            result.validate(m, s)?;
            validate_result_outputs(&output, m, s, &result)?;
            Ok(())
        })();
        if let Err(error) = validation {
            receipt.state = JobStatus::Failed;
            receipt.error = Some(format!("结果检查失败：{error}"));
        }
    }
    for entry in walkdir::WalkDir::new(job_dir).follow_links(false) {
        let entry = entry?;
        if entry.file_type().is_symlink() {
            receipt.state = JobStatus::Failed;
            receipt.error = Some("输出包含符号链接".into());
            continue;
        }
        if entry.file_type().is_file() {
            let relative = entry
                .path()
                .strip_prefix(job_dir)?
                .to_string_lossy()
                .replace('\\', "/");
            if relative == "receipt.json"
                || relative.ends_with(".lock")
                || relative.ends_with(".partial")
            {
                continue;
            }
            receipt.artifacts.push(OutputFile {
                path: relative,
                size: entry.metadata()?.len(),
            });
        }
    }
    write_json(&job_dir.join("receipt.json"), &receipt)?;
    Ok(())
}

fn query(dir: &Path, m: &SimulationManifest, s: &SimulationShard) -> Result<JobReceipt> {
    let mut receipt: JobReceipt = read_json(&dir.join("receipt.json"))?;
    if receipt.run_id != m.run_id
        || receipt.attempt_id != m.attempt_id
        || receipt.shard_id != s.id
        || receipt.manifest_id != m.id
    {
        bail!("远程回执身份不匹配");
    }
    if matches!(
        receipt.state,
        JobStatus::Running | JobStatus::Submitted | JobStatus::Queued
    ) {
        if receipt.backend == "slurm" {
            if let Some(id) = &receipt.scheduler_id {
                let account = Command::new("sacct")
                    .args([
                        "-j",
                        id,
                        "--noheader",
                        "--parsable2",
                        "--format=JobIDRaw,State,ExitCode",
                    ])
                    .output()?;
                if account.status.success() {
                    if let Some(line) = String::from_utf8_lossy(&account.stdout)
                        .lines()
                        .find(|line| line.starts_with(&format!("{id}|")))
                    {
                        let fields = line.split('|').collect::<Vec<_>>();
                        match fields.get(1).copied().unwrap_or("") {
                            s if s.starts_with("CANCELLED") => {
                                receipt.state = JobStatus::Cancelled;
                                receipt.finished_at = Some(now());
                            }
                            "FAILED" | "TIMEOUT" | "OUT_OF_MEMORY" | "NODE_FAIL" => {
                                receipt.state = JobStatus::Failed;
                                receipt.error = Some(format!("外部调度器终止：{}", fields[1]));
                                receipt.finished_at = Some(now());
                            }
                            "COMPLETED" if receipt.state != JobStatus::Succeeded => {
                                receipt.state = JobStatus::Unknown;
                                receipt.error = Some("Slurm 已结束但监督程序没有最终回执".into());
                            }
                            _ => {}
                        }
                    }
                }
            } else {
                let output = Command::new("squeue")
                    .args([
                        "--noheader",
                        "--name",
                        &format!("haopaper-{}", s.id),
                        "--format=%i|%T|%u",
                    ])
                    .output()?;
                let text = String::from_utf8(output.stdout)?;
                let matches = text.lines().collect::<Vec<_>>();
                if matches.len() == 1 {
                    receipt.scheduler_id = matches[0].split('|').next().map(Into::into);
                    receipt.state = JobStatus::Queued;
                } else {
                    receipt.state = JobStatus::Unknown;
                    receipt.error = Some("无法唯一核对 Slurm 提交回执".into());
                }
            }
        } else if receipt.boot_id != boot_id()? {
            receipt.state = JobStatus::Unknown;
            receipt.error = Some("服务器已重启，原作业需核对检查点".into());
        } else if let Some(pid) = receipt.process_pid {
            if process_start(pid) != receipt.process_start {
                receipt.state = JobStatus::Unknown;
                receipt.error = Some("原进程已不在且未取得终态回执".into());
            }
        }
    }
    Ok(receipt)
}

fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock_exclusive()
        .context("作业或控制权正在由另一个操作管理")?;
    Ok(file)
}
fn check_owner(dir: &Path, owner: &JobOwner) -> Result<()> {
    let current: JobOwner = read_json(&dir.join("owner.json"))?;
    if current.run_id != owner.run_id
        || current.instance_id != owner.instance_id
        || current.generation != owner.generation
    {
        bail!("当前控制者或代次已改变，拒绝旧客户端派发");
    }
    Ok(())
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_reader(File::open(path)?)?)
}
fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let tmp = path.with_extension(format!("{}.partial", new_id()));
    let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    serde_json::to_writer(&mut file, value)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)?;
    Ok(())
}
fn print_json<T: serde::Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string(value)?);
    Ok(())
}
fn checked_file(root: &Path, relative: &str) -> Result<PathBuf> {
    relative_path(relative)?;
    let root = fs::canonicalize(root)?;
    let path = fs::canonicalize(root.join(relative))?;
    if !path.starts_with(&root) || !path.is_file() {
        bail!("任务文件缺失或越界");
    }
    Ok(path)
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
#[cfg(target_os = "linux")]
fn boot_id() -> Result<String> {
    Ok(fs::read_to_string("/proc/sys/kernel/random/boot_id")?
        .trim()
        .into())
}
#[cfg(not(target_os = "linux"))]
fn boot_id() -> Result<String> {
    bail!("JobRunner 的独立作业后端需要 Linux")
}
#[cfg(target_os = "linux")]
fn process_start(pid: u32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)
        .map(Into::into)
}
#[cfg(not(target_os = "linux"))]
fn process_start(_pid: u32) -> Option<String> {
    None
}
#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}
#[cfg(not(unix))]
fn detach(_command: &mut Command) {}
#[cfg(unix)]
fn new_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}
#[cfg(not(unix))]
fn new_process_group(_command: &mut Command) {}
#[cfg(unix)]
fn kill_owned_group(child: &mut std::process::Child) -> Result<()> {
    if child.try_wait()?.is_none() {
        let result = unsafe { libc::kill(-(child.id() as i32), libc::SIGTERM) };
        if result < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}
#[cfg(not(unix))]
fn kill_owned_group(child: &mut std::process::Child) -> Result<()> {
    child.kill()?;
    Ok(())
}

#[cfg(unix)]
fn kill_owned_group_force(child: &mut std::process::Child) -> Result<()> {
    if child.try_wait()?.is_none() {
        let result = unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        if result < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}
#[cfg(not(unix))]
fn kill_owned_group_force(child: &mut std::process::Child) -> Result<()> {
    child.kill()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shard(experiment_id: &str) -> SimulationShard {
        SimulationShard {
            id: new_id(),
            seed: 42,
            parameters: serde_json::json!({}),
            experiment_id: experiment_id.into(),
            baseline: None,
        }
    }

    #[test]
    fn unit_tests_do_not_receive_the_simulation_config_argument() {
        let entry = Path::new("tests/test_core.py");
        let config = Path::new("/tmp/config.json");
        assert_eq!(
            python_script_args(&shard("unit_tests"), entry, config),
            vec![std::ffi::OsString::from("tests/test_core.py")]
        );
        assert_eq!(
            python_script_args(&shard("e1"), entry, config),
            vec![
                std::ffi::OsString::from("tests/test_core.py"),
                std::ffi::OsString::from("--config"),
                std::ffi::OsString::from("/tmp/config.json"),
            ]
        );
    }

    #[test]
    fn a_failed_shard_carries_its_stderr_tail() {
        let directory = std::env::temp_dir().join(format!("haopaper-runner-{}", new_id()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("stderr.log"),
            "Traceback\nModuleNotFoundError: No module named 'haopaper_sim'\n",
        )
        .unwrap();
        let error = failure_error(&directory, Some(1));
        assert!(error.contains("退出码 1"), "{error}");
        assert!(error.contains("ModuleNotFoundError"), "{error}");
        fs::write(directory.join("stderr.log"), "").unwrap();
        assert_eq!(failure_error(&directory, Some(2)), "退出码 2");
        let _ = fs::remove_dir_all(&directory);
    }

    fn output_fixture() -> (SimulationManifest, ShardResult) {
        let manifest: SimulationManifest = serde_json::from_value(serde_json::json!({
            "contract_version":CONTRACT_VERSION,"id":"00000000-0000-4000-8000-000000000001",
            "project_id":"00000000-0000-4000-8000-000000000002","run_id":"00000000-0000-4000-8000-000000000003",
            "attempt_id":"00000000-0000-4000-8000-000000000004","research_revision":1,
            "theory_ref":{"id":"t","revision":1},"experiment_ref":{"id":"e","revision":1},"code_ref":{"id":"c","revision":1},
            "git_commit":null,"purpose":"exploration","proof_obligation_refs":[],"language":"python",
            "target_id":"remote","runtime_profile_id":"python","runtime_version":"3.13","executable":"python3",
            "uv_executable":null,"environment_directory":"/tmp/env","environment_setup_revision":1,
            "dependencies":[],"dependency_snapshot":"none","required_toolboxes":[],"entrypoint":"run.py",
            "test_entrypoint":"test.py","parameter_space":{},"seeds":[1],"baseline_implementations":[],
            "shards":[{"id":"00000000-0000-4000-8000-000000000005","seed":1,"parameters":{},"experiment_id":"e1","baseline":null}],
            "metrics":[{"name":"success_rate","unit":"ratio","definition":"fraction","direction":"maximize"}],
            "cpu":2,"memory_mb":512,"gpu_devices":[],"expected_outputs":["result.json"],
            "operation_timeout_seconds":45,"heartbeat_seconds":3,"result_schema":1,
            "owner":{"run_id":"00000000-0000-4000-8000-000000000003","instance_id":"instance","generation":1}
        })).unwrap();
        let shard = manifest.shards[0].clone();
        let result = ShardResult {
            schema_version: 1,
            run_id: manifest.run_id.clone(),
            attempt_id: manifest.attempt_id.clone(),
            shard_id: shard.id.clone(),
            seed: shard.seed,
            parameters: shard.parameters.clone(),
            metrics: vec![MetricResult {
                name: "success_rate".into(),
                unit: "ratio".into(),
                value: Some(0.5),
                standard_error: None,
                sample_count: Some(10),
                method: "main".into(),
                conditions: serde_json::json!({"trial":"matched"}),
            }],
            files: vec![],
            notes: vec![],
        };
        (manifest, result)
    }

    #[test]
    fn smoke_does_not_require_formal_outputs() {
        let directory = std::env::temp_dir().join(format!("haopaper-runner-out-{}", new_id()));
        fs::create_dir_all(&directory).unwrap();
        let (manifest, result) = output_fixture();
        let mut smoke = manifest.shards[0].clone();
        smoke.experiment_id = "smoke".into();
        assert!(validate_result_outputs(&directory, &manifest, &smoke, &result).is_ok());
        let mut formal = manifest.shards[0].clone();
        formal.experiment_id = "e1".into();
        assert!(validate_result_outputs(&directory, &manifest, &formal, &result).is_err());
        let _ = fs::remove_dir_all(&directory);
    }

    /// 冻结期望 plots/x.png、模型写到 figures/x.png 时按同一路径互换接受。
    #[test]
    fn a_plot_named_under_the_other_figure_directory_is_accepted() {
        let directory = std::env::temp_dir().join(format!("haopaper-runner-swap-{}", new_id()));
        let (mut manifest, result) = output_fixture();
        manifest.expected_outputs = vec!["plots/ber.png".into(), "tables/summary.csv".into()];
        fs::create_dir_all(directory.join("figures")).unwrap();
        fs::create_dir_all(directory.join("tables")).unwrap();
        fs::write(directory.join("figures/ber.png"), "png").unwrap();
        fs::write(directory.join("tables/summary.csv"), "a,b\n1,2\n").unwrap();
        let mut formal = manifest.shards[0].clone();
        formal.experiment_id = "e1".into();
        assert!(validate_result_outputs(&directory, &manifest, &formal, &result).is_ok());

        // 反方向同样接受。
        fs::create_dir_all(directory.join("plots")).unwrap();
        manifest.expected_outputs = vec!["figures/ber.png".into()];
        fs::write(directory.join("plots/ber.png"), "png").unwrap();
        assert!(validate_result_outputs(&directory, &manifest, &formal, &result).is_ok());

        // 两个目录都没有则仍然失败。
        manifest.expected_outputs = vec!["plots/absent.png".into()];
        let err = validate_result_outputs(&directory, &manifest, &formal, &result).unwrap_err();
        assert!(err.to_string().contains("plots/absent.png"), "{err}");
        let _ = fs::remove_dir_all(&directory);
    }
}
