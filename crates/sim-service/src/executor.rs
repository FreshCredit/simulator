//! Job execution module
//!
//! Spawns sim-runner subprocess to execute simulation jobs.
//!
//! SIM-001: Does not import sim-runner directly. Uses subprocess spawning.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tracing::{debug, error, info};

use crate::artifacts::ArtifactStore;
use crate::blockchain::BlockchainAnchor;
use crate::jobs::{Job, JobStatus, JobStore};

const MAX_CONCURRENT_RUNNERS: usize = 4;
const RUNNER_TIMEOUT_SECS: u64 = 120;

const SENSITIVE_CHILD_ENV_KEYS: &[&str] = &[
    "GEMINI_API_KEY",
    "SIM_SERVICE_API_KEY",
    "BRIDGE_API_KEY",
    "API_KEY",
    "JWT_SECRET",
    "DATABASE_URL",
    "TURSO_AUTH_TOKEN",
    "FRESHCREDIT_TOKEN_ENCRYPTION_KEY",
];

fn scrub_sensitive_env(cmd: &mut Command) {
    for key in SENSITIVE_CHILD_ENV_KEYS {
        cmd.env_remove(key);
    }
}

fn runner_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_CONCURRENT_RUNNERS))
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Configuration for job executor
#[derive(Debug, Clone)]
pub struct ExecutorConfig {
    /// Path to sim-runner binary
    pub sim_runner_path: PathBuf,
    /// Base directory for artifact output
    pub artifacts_dir: PathBuf,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for ExecutorConfig {
    fn default() -> Self {
        Self {
            sim_runner_path: PathBuf::from("sim-runner"),
            artifacts_dir: PathBuf::from("./artifacts"),
        }
    }
}

#[allow(clippy::too_many_lines)]
/// Execute a job by spawning sim-runner subprocess
pub async fn execute_job(job: Job, store: Arc<JobStore>, config: ExecutorConfig) {
    let job_id = job.id.clone();
    if !ArtifactStore::is_valid_run_id(&job_id) {
        error!("Rejected invalid job_id for execution: {}", job_id);
        store.update_status(&job_id, JobStatus::Failed);
        return;
    }
    info!("Starting execution of job {}", job_id);

    let Ok(_permit) = runner_semaphore().acquire().await else {
        store.update_status(&job_id, JobStatus::Failed);
        return;
    };
    // Transition to Running only after acquiring the runner permit so queued jobs are accurately reported.
    store.update_status(&job_id, JobStatus::Running);

    // Build output directory path
    let output_dir = config.artifacts_dir.join(&job_id);

    // Build command arguments
    let mut cmd = Command::new(&config.sim_runner_path);
    scrub_sensitive_env(&mut cmd);
    cmd.kill_on_drop(true);
    cmd.arg("run")
        .arg("--agents")
        .arg(job.request.agent_count.to_string())
        .arg("--ticks")
        .arg(job.request.max_ticks.to_string())
        .arg("--stage")
        .arg(job.request.stage.to_string())
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        .arg("--seed")
        .arg(job.request.seed.to_string())
        .arg("--output")
        .arg(&output_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    info!(
        "Executing: {} run --agents {} --ticks {} --stage {} --seed {} --output {:?}",
        config.sim_runner_path.display(),
        job.request.agent_count,
        job.request.max_ticks,
        job.request.stage,
        job.request.seed,
        output_dir
    );

    // Spawn the process
    match cmd.spawn() {
        Ok(mut child) => {
            const MAX_STDERR_BYTES: u64 = 64 * 1024;
            let stderr_task = child.stderr.take().map(|stderr| {
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let _ = stderr.take(MAX_STDERR_BYTES).read_to_end(&mut buf).await;
                    String::from_utf8_lossy(&buf).into_owned()
                })
            });
            // Wait for completion with bounded wall-clock timeout and explicit kill()+wait() reaping.
            match tokio::time::timeout(Duration::from_secs(RUNNER_TIMEOUT_SECS), child.wait()).await
            {
                Ok(Ok(status)) => {
                    let stderr_text = match stderr_task {
                        Some(h) => h.await.unwrap_or_default(),
                        None => String::new(),
                    };
                    if status.success() {
                        info!("Job {} completed successfully", job_id);

                        // === BLOCKCHAIN ANCHORING ===
                        // Anchor simulation results to testnet
                        debug!("Initiating blockchain anchoring for job {}", job_id);

                        // TAG: surface=simulation owner=research-team rule=SIM-001
                        let blockchain = BlockchainAnchor::from_env();
                        if blockchain.is_enabled() {
                            // Read the metrics file to get hash
                            let metrics_path = output_dir.join("metrics.json");
                            match blockchain.hash_file(&metrics_path).await {
                                Ok(metrics_hash) => {
                                    match blockchain
                                        .anchor_simulation(
                                            &job_id,
                                            &job.request.stage.to_string(),
                                            job.request.agent_count,
                                            &metrics_hash,
                                        )
                                        .await
                                    {
                                        Ok(receipt) => {
                                            info!(
                                                "Job {} anchored to testnet block {} (extrinsic: {:?})",
                                                job_id,
                                                receipt.block_number.unwrap_or(0),
                                                receipt.extrinsic_hash
                                            );

                                            // Save receipt alongside metrics
                                            // P0-PERF: Wrap blocking I/O in spawn_blocking
                                            let receipt_path =
                                                output_dir.join("anchor_receipt.json");
                                            let receipt_json =
                                                serde_json::to_string_pretty(&receipt)
                                                    .unwrap_or_default();
                                            let path_clone = receipt_path.clone();
                                            if let Err(e) = tokio::task::spawn_blocking(move || {
                                                std::fs::write(&path_clone, receipt_json)
                                                // TAG: surface=simulation owner=research-team rule=SIM-001
                                            })
                                            .await
                                            {
                                                error!("Failed to save anchor receipt: {}", e);
                                            }
                                        }
                                        Err(e) => {
                                            error!("Failed to anchor job {}: {}", job_id, e);
                                            // Don't fail the job - anchoring is best-effort
                                        }
                                    }
                                }
                                Err(e) => {
                                    error!("Failed to hash metrics for job {}: {}", job_id, e);
                                }
                            }
                        } else {
                            debug!("Blockchain anchoring disabled for job {}", job_id);
                        }

                        // The run_id is the job_id (we use job_id as output directory name)
                        store.complete(&job_id, job_id.clone());
                    } else {
                        error!("Job {} failed: {}", job_id, stderr_text);
                        let _ = tokio::fs::remove_dir_all(&output_dir).await;
                        store.fail(
                            &job_id,
                            format!("Exit code: {:?}, stderr: {}", status.code(), stderr_text),
                        );
                    }
                }
                Ok(Err(e)) => {
                    error!("Job {} failed to wait: {}", job_id, e);
                    let _ = tokio::fs::remove_dir_all(&output_dir).await;
                    store.fail(&job_id, format!("Process wait error: {e}"));
                }
                Err(_) => {
                    let _ = child.kill().await;
                    if let Some(h) = stderr_task {
                        h.abort();
                    }
                    let _ = tokio::fs::remove_dir_all(&output_dir).await;
                    error!(
                        "Job {} timed out after {}s (process killed and reaped)",
                        job_id, RUNNER_TIMEOUT_SECS
                    );
                    store.fail(
                        &job_id,
                        format!("Job timed out after {RUNNER_TIMEOUT_SECS}s"),
                    );
                }
            }
        }
        Err(e) => {
            error!("Job {} failed to spawn: {}", job_id, e);
            store.fail(&job_id, format!("Failed to spawn sim-runner: {e}"));
        }
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Spawn job execution in background
pub fn spawn_job_execution(job: Job, store: Arc<JobStore>, config: ExecutorConfig) {
    tokio::spawn(async move {
        execute_job(job, store, config).await;
    });
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Execute an experiment by spawning sim-runner subprocess
#[allow(clippy::too_many_arguments)]
/// # Errors
///
/// Returns an error if the operation fails.
pub async fn execute_experiment(
    experiment_id: String,
    run_id: String,
    agents: usize,
    ticks: u64,
    replications: u32,
    seed: u64,
    _pde4b_variance: String,
    config: ExecutorConfig,
) -> Result<(), String> {
    if !ArtifactStore::is_valid_run_id(&experiment_id) || !ArtifactStore::is_valid_run_id(&run_id) {
        return Err("Invalid experiment_id or run_id (must match [A-Za-z0-9_-]+)".to_string());
    }
    info!(
        "Starting execution of experiment {} (run: {})",
        experiment_id, run_id
    );

    let _permit = runner_semaphore()
        .acquire()
        .await
        .map_err(|_| "Runner concurrency semaphore closed".to_string())?;

    // Build output directory path
    let output_dir = config.artifacts_dir.join(&run_id);

    // Build command arguments for experiment
    let mut cmd = Command::new(&config.sim_runner_path);
    scrub_sensitive_env(&mut cmd);
    cmd.kill_on_drop(true);
    cmd.arg("experiment")
        .arg(&experiment_id)
        .arg("--agents")
        .arg(agents.to_string())
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        .arg("--ticks")
        .arg(ticks.to_string())
        .arg("--replications")
        .arg(replications.to_string())
        .arg("--seed")
        .arg(seed.to_string())
        .arg("--output")
        .arg(&output_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    info!(
        "Executing: {} experiment {} --agents {} --ticks {} --replications {} --seed {} --output {:?}",
        config.sim_runner_path.display(),
        experiment_id,
        agents,
        ticks,
        replications,
        seed,
        output_dir
    );

    // Spawn the process
    match cmd.spawn() {
        Ok(child) => {
            // Wait for completion with bounded wall-clock timeout
            match tokio::time::timeout(
                Duration::from_secs(RUNNER_TIMEOUT_SECS),
                child.wait_with_output(),
            )
            .await
            {
                Ok(Ok(output)) => {
                    if output.status.success() {
                        info!("Experiment {} completed successfully", run_id);
                        Ok(())
                    // TAG: surface=simulation owner=research-team rule=SIM-001
                    } else {
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        error!("Experiment {} failed: {}", run_id, stderr);
                        Err(format!(
                            "Exit code: {:?}, stderr: {}",
                            output.status.code(),
                            stderr
                        ))
                    }
                }
                Ok(Err(e)) => {
                    error!("Experiment {} failed to wait: {}", run_id, e);
                    Err(format!("Process wait error: {e}"))
                }
                Err(_) => {
                    error!(
                        "Experiment {} timed out after {}s (process killed)",
                        run_id, RUNNER_TIMEOUT_SECS
                    );
                    Err(format!("Experiment timed out after {RUNNER_TIMEOUT_SECS}s"))
                }
            }
        }
        Err(e) => {
            error!("Experiment {} failed to spawn: {}", run_id, e);
            Err(format!("Failed to spawn sim-runner: {e}"))
        }
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Spawn experiment execution in background
#[allow(clippy::too_many_arguments)]
pub fn spawn_experiment_execution(
    experiment_id: String,
    run_id: String,
    agents: usize,
    ticks: u64,
    replications: u32,
    seed: u64,
    pde4b_variance: String,
    config: ExecutorConfig,
) {
    tokio::spawn(async move {
        let _ = execute_experiment(
            experiment_id,
            run_id,
            agents,
            ticks,
            replications,
            seed,
            pde4b_variance,
            config,
        )
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_executor_config_default() {
        let config = ExecutorConfig::default();
        assert_eq!(config.sim_runner_path, PathBuf::from("sim-runner"));
        assert_eq!(config.artifacts_dir, PathBuf::from("./artifacts"));
    }

    #[test]
    fn test_job_output_path() {
        let config = ExecutorConfig {
            sim_runner_path: PathBuf::from("/usr/bin/sim-runner"),
            artifacts_dir: PathBuf::from("/data/artifacts"),
        };
        let job_id = "test-job-123";
        let output_dir = config.artifacts_dir.join(job_id);
        assert_eq!(output_dir, PathBuf::from("/data/artifacts/test-job-123"));
    }
}
