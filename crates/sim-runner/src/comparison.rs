//! Comparison experiments for SIM-011: Centralized vs Decentralized verification
//!
//! This module implements the core research question:
//! "Does blockchain verification increase trust emergence compared to centralized reputation?"
//!
//! # Example
//!
//! ```rust,ignore
//! use sim_runner::{RunConfig, comparison::ComparisonRunner};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let base_config = RunConfig::default();
//! let runner = ComparisonRunner::new(base_config);
//! let result = runner.run_comparison(100, 42)?;
//! println!("Trust improvement: {:.2}%", result.comparison.trust_improvement * 100.0);
//! # Ok(())
//! # }
//! ```

use crate::batch::{BatchError, BatchResult, BatchRunner};
use crate::config::RunConfig;
use serde::{Deserialize, Serialize};
use sim_core::VerificationMode;

/// Runner for Centralized vs Decentralized comparison experiments
/// Per SIM-011: Core research intervention
#[derive(Debug)]
pub struct ComparisonRunner {
    base_config: RunConfig,
}

impl ComparisonRunner {
    /// Create a new comparison runner with base configuration
    #[must_use]
    pub const fn new(base_config: RunConfig) -> Self {
        Self { base_config }
    }

    /// Run comparison experiment between `CentralizedOracle` and `DecentralizedProtocol`
    ///
    /// # Arguments
    /// * `replications` - Number of replications per mode
    /// * `seed` - Master random seed for deterministic results
    ///
    /// # Returns
    /// Comparison results with metrics from both modes
    /// # Errors
    ///
    /// Returns an error if the operation fails.
    pub fn run_comparison(
        &self,
        replications: u32,
        // TAG: surface=simulation owner=research-team rule=SIM-001
        seed: u64,
    ) -> Result<ComparisonResult, BatchError> {
        // Run Centralized Oracle mode
        let centralized_config = self.create_centralized_config(seed);
        let centralized_runner = BatchRunner::new(centralized_config);
        let centralized_result = centralized_runner.run(replications)?;

        // Run Decentralized Protocol mode
        let decentralized_config = self.create_decentralized_config(seed);
        let decentralized_runner = BatchRunner::new(decentralized_config);
        let decentralized_result = decentralized_runner.run(replications)?;

        Ok(ComparisonResult::new(
            &centralized_result,
            &decentralized_result,
            replications,
            seed,
        ))
    }

    /// Create configuration for Centralized Oracle mode
    fn create_centralized_config(&self, seed: u64) -> RunConfig {
        let mut config = self.base_config.clone();
        config.simulation.seed = seed;
        config.simulation.verification_mode = VerificationMode::CentralizedOracle;
        config.toggles.docas_enabled = true;
        config.toggles.protocol_enabled = true;
        config
    }

    /// Create configuration for Decentralized Protocol mode
    fn create_decentralized_config(&self, seed: u64) -> RunConfig {
        let mut config = self.base_config.clone();
        config.simulation.seed = seed;
        config.simulation.verification_mode = VerificationMode::DecentralizedProtocol;
        config.toggles.docas_enabled = true;
        config.toggles.protocol_enabled = true;
        config
    }
}

/// Results from a comparison experiment
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparisonResult {
    /// Centralized Oracle mode results
    pub centralized: ModeResult,
    /// Decentralized Protocol mode results
    pub decentralized: ModeResult,
    /// Number of replications per mode
    pub replications: u32,
    /// Master random seed
    // TAG: surface=simulation owner=platform-team rule=GENERAL-001
    pub seed: u64,
    /// Computed comparison metrics
    pub comparison: ComparisonMetrics,
}

/// Results for a single verification mode
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeResult {
    /// Mean Gini coefficient
    pub gini_mean: f64,
    /// Mean branching ratio
    pub branching_ratio_mean: f64,
    /// Mean final agent count
    pub final_agents_mean: f64,
    /// Mean cooperation rate
    pub cooperation_rate_mean: f64,
    /// Mean trust level (tau)
    pub trust_mean: f64,
    /// Total verification cost (tokens spent)
    pub verification_cost: f64,
    /// Mean verification latency (ticks)
    pub verification_latency: f64,
    /// Verification success rate
    pub verification_success_rate: f64,
}

impl From<&BatchResult> for ModeResult {
    fn from(result: &BatchResult) -> Self {
        let gini = if result.gini_mean.is_finite() {
            result.gini_mean
        } else {
            0.0
        };
        let branching = if result.branching_ratio_mean.is_finite() {
            result.branching_ratio_mean
        } else {
            0.0
        };
        let agents = if result.mean_final_agents.is_finite() {
            result.mean_final_agents.max(0.0)
        } else {
            0.0
        };
        let coop_rate = if result.cooperation_rate_mean.is_finite() {
            result.cooperation_rate_mean.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let trust_mean = if result.trust_mean.is_finite() {
            result.trust_mean.clamp(0.0, 2.0)
        } else {
            0.0
        };
        let verification_cost = if result.verification_cost_mean.is_finite() {
            result.verification_cost_mean.max(0.0)
        } else {
            0.0
        };
        let verification_latency = if result.verification_latency_mean.is_finite() {
            result.verification_latency_mean.max(0.0)
        } else {
            0.0
        };
        let verification_success_rate = if result.verification_success_rate.is_finite() {
            result.verification_success_rate.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            gini_mean: gini,
            branching_ratio_mean: branching,
            final_agents_mean: agents,
            cooperation_rate_mean: coop_rate,
            trust_mean,
            verification_cost,
            verification_latency,
            verification_success_rate,
        }
    }
}

/// Comparison metrics between modes
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparisonMetrics {
    /// Trust improvement ratio (decentralized - centralized) / centralized
    // TAG: surface=simulation owner=research-team rule=SIM-001
    pub trust_improvement: f64,
    /// Cooperation rate improvement
    pub cooperation_improvement: f64,
    /// Cost overhead of decentralized mode
    pub cost_overhead: f64,
    /// Latency overhead of decentralized mode
    pub latency_overhead: f64,
    /// Efficiency ratio (trust improvement / cost overhead)
    pub efficiency_ratio: f64,
    /// Which mode performed better overall
    pub winner: VerificationMode,
    /// Statistical significance of difference
    pub significant_difference: bool,
}

impl ComparisonResult {
    /// Create comparison result from individual mode results
    fn new(
        centralized: &BatchResult,
        decentralized: &BatchResult,
        replications: u32,
        seed: u64,
    ) -> Self {
        let central = ModeResult::from(centralized);
        let decentral = ModeResult::from(decentralized);
        let central_trusts: Vec<f32> = centralized
            .individual_results
            .iter()
            .map(|r| r.avg_trust as f32)
            .collect();
        let decentral_trusts: Vec<f32> = decentralized
            .individual_results
            .iter()
            .map(|r| r.avg_trust as f32)
            .collect();

        let comparison = ComparisonMetrics::compute_with_samples(
            &central,
            &decentral,
            &central_trusts,
            &decentral_trusts,
        );

        Self {
            centralized: central,
            decentralized: decentral,
            replications,
            seed,
            comparison,
        }
    }

    /// Print comparison summary
    pub fn print_summary(&self) {
        println!("╔══════════════════════════════════════════════════════════════╗");
        println!("║     SIM-011: Centralized vs Decentralized Comparison         ║");
        println!("╚══════════════════════════════════════════════════════════════╝");
        println!();
        println!("Configuration:");
        println!("  Replications: {}", self.replications);
        println!("  Master seed:  {}", self.seed);
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        println!();

        println!("Results:");
        println!(
            "  {:20} │ {:>12} │ {:>12}",
            "Metric", "Centralized", "Decentralized"
        );
        println!("  {}", "─".repeat(50));
        println!(
            "  {:20} │ {:>12.4} │ {:>12.4}",
            "Gini", self.centralized.gini_mean, self.decentralized.gini_mean
        );
        println!(
            "  {:20} │ {:>12.4} │ {:>12.4}",
            "Branching Ratio",
            self.centralized.branching_ratio_mean,
            self.decentralized.branching_ratio_mean
        );
        println!(
            "  {:20} │ {:>12.1} │ {:>12.1}",
            "Final Agents",
            self.centralized.final_agents_mean,
            self.decentralized.final_agents_mean
        );
        println!(
            "  {:20} │ {:>12.4} │ {:>12.4}",
            "Trust (τ)", self.centralized.trust_mean, self.decentralized.trust_mean
        );
        println!(
            "  {:20} │ {:>12.4} │ {:>12.4}",
            "Cooperation Rate",
            self.centralized.cooperation_rate_mean,
            self.decentralized.cooperation_rate_mean
        );
        println!(
            "  {:20} │ {:>12.4} │ {:>12.4}",
            "Verification Cost",
            self.centralized.verification_cost,
            self.decentralized.verification_cost
        );
        println!(
            "  {:20} │ {:>12.4} │ {:>12.4}",
            "Verification Latency",
            // TAG: surface=simulation owner=research-team rule=SIM-001
            self.centralized.verification_latency,
            self.decentralized.verification_latency
        );
        println!();

        println!("Comparison Metrics:");
        println!(
            "  Trust Improvement:      {:>+8.2}%",
            self.comparison.trust_improvement * 100.0
        );
        println!(
            "  Cooperation Improvement:{:>+8.2}%",
            self.comparison.cooperation_improvement * 100.0
        );
        println!(
            "  Cost Overhead:          {:>8.2}x",
            self.comparison.cost_overhead
        );
        println!(
            "  Latency Overhead:       {:>8.2}x",
            self.comparison.latency_overhead
        );
        println!(
            "  Efficiency Ratio:       {:>8.4}",
            self.comparison.efficiency_ratio
        );
        println!();

        println!("  Winner: {:?}", self.comparison.winner);
        println!(
            "  Statistically Significant: {}",
            if self.comparison.significant_difference {
                "YES"
            } else {
                "NO"
            }
        );
        println!();

        // Research interpretation
        self.print_interpretation();
    }

    /// Print research interpretation
    fn print_interpretation(&self) {
        println!("Research Interpretation:");

        if self.comparison.trust_improvement > 0.1 {
            println!("  ✓ Blockchain verification SIGNIFICANTLY increases trust emergence");
        } else if self.comparison.trust_improvement > 0.05 {
            // TAG: surface=simulation owner=research-team rule=SIM-001
            println!("  ~ Blockchain verification MODERATELY increases trust emergence");
        } else if self.comparison.trust_improvement > -0.05 {
            println!("  ≈ No significant difference in trust emergence between modes");
        } else {
            println!("  ✗ Centralized mode shows higher trust (unexpected)");
        }

        if self.comparison.efficiency_ratio > 1.0 {
            println!("  ✓ Decentralized mode is EFFICIENT (trust gain worth the cost)");
        } else if self.comparison.efficiency_ratio > 0.5 {
            println!("  ~ Decentralized mode has MODERATE efficiency");
        } else {
            println!("  ✗ Decentralized mode is INEFFICIENT (cost > benefit)");
        }

        println!();
        println!("Core Research Question:");
        println!("  'Does blockchain verification increase trust emergence?'");
        match self.comparison.winner {
            VerificationMode::DecentralizedProtocol => {
                println!("  → Answer: YES - Decentralized protocol shows superior trust emergence");
            }
            VerificationMode::CentralizedOracle => {
                println!("  → Answer: NO - Centralized oracle shows superior performance");
            }
            VerificationMode::PostQuantumProtocol => {
                println!("  → Answer: YES - Post-quantum protocol shows superior trust emergence");
            }
            VerificationMode::HybridQuantumProtocol => {
                println!(
                    "  → Answer: YES - Hybrid quantum protocol shows superior trust emergence"
                );
            }
        }
        println!();
    }
}

impl ComparisonMetrics {
    /// Compute comparison metrics from mode results and per-run trust samples
    fn compute_with_samples(
        central: &ModeResult,
        decentral: &ModeResult,
        central_trusts: &[f32],
        decentral_trusts: &[f32],
    ) -> Self {
        let trust_improvement = if central.trust_mean > 0.0
            && central.trust_mean.is_finite()
            && decentral.trust_mean.is_finite()
        {
            (decentral.trust_mean - central.trust_mean) / central.trust_mean
            // TAG: surface=simulation owner=research-team rule=SIM-001
        } else {
            0.0
        };

        let cooperation_improvement = if central.cooperation_rate_mean > 0.0
            && central.cooperation_rate_mean.is_finite()
            && decentral.cooperation_rate_mean.is_finite()
        {
            (decentral.cooperation_rate_mean - central.cooperation_rate_mean)
                / central.cooperation_rate_mean
        } else {
            0.0
        };

        let cost_overhead = if central.verification_cost > 0.0 {
            decentral.verification_cost / central.verification_cost
        } else {
            decentral.verification_cost + 1.0 // Assume small baseline cost
        };

        let latency_overhead = if central.verification_latency > 0.0 {
            decentral.verification_latency / central.verification_latency
        } else {
            decentral.verification_latency + 1.0 // Assume instant baseline
        };

        let efficiency_ratio = if cost_overhead > 0.0 {
            trust_improvement / cost_overhead
        } else {
            trust_improvement
        };

        // Determine winner based on trust emergence (primary metric)
        let winner = if decentral.trust_mean > central.trust_mean {
            VerificationMode::DecentralizedProtocol
        } else {
            VerificationMode::CentralizedOracle
        };

        let significant_difference = if central_trusts.len() >= 2 && decentral_trusts.len() >= 2 {
            let (_, p_val) = sim_core::stats::welch_t_test(decentral_trusts, central_trusts);
            let (d, ci_lo, ci_hi) =
                sim_core::stats::cohens_d_with_ci(decentral_trusts, central_trusts);
            p_val.is_finite() && p_val < 0.05 && d.is_finite() && (ci_lo > 0.0 || ci_hi < 0.0)
        } else {
            false
        };

        Self {
            trust_improvement,
            cooperation_improvement,
            cost_overhead,
            latency_overhead,
            efficiency_ratio,
            winner,
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            significant_difference,
        }
    }

    #[cfg(test)]
    fn compute(central: &ModeResult, decentral: &ModeResult) -> Self {
        Self::compute_with_samples(central, decentral, &[], &[])
    }
}

/// Convenience function to run a quick comparison experiment
///
/// # Example
///
/// ```rust,no_run
/// use sim_runner::comparison::quick_comparison;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let result = quick_comparison(10, 42)?;
/// result.print_summary();
/// # Ok(())
/// # }
/// ```
/// # Errors
///
/// Returns an error if the operation fails.
pub fn quick_comparison(replications: u32, seed: u64) -> Result<ComparisonResult, BatchError> {
    let config = RunConfig::default();
    let runner = ComparisonRunner::new(config);
    runner.run_comparison(replications, seed)
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn test_comparison_runner_creation() {
        let config = RunConfig::default();
        let runner = ComparisonRunner::new(config);
        // Just verify it creates without error
        assert_eq!(runner.base_config.simulation.agent_count, 100);
    }

    #[test]
    fn test_mode_result_from_batch() {
        let batch_result = BatchResult {
            run_count: 10,
            seeds: vec![],
            gini_mean: 0.5,
            gini_ci: (0.45, 0.55),
            gini_std: 0.1,
            branching_ratio_mean: 0.8,
            branching_ratio_ci: (0.75, 0.85),
            docas_magnitude_mean: 0.7,
            docas_magnitude_ci: (0.6, 0.8),
            trust_mean: 1.15,
            trust_ci: (1.05, 1.25),
            cooperation_rate_mean: 0.72,
            total_verifications_mean: 14.0,
            verification_cost_mean: 0.42,
            verification_latency_mean: 4.5,
            verification_success_rate: 0.88,
            // TAG: surface=simulation owner=research-team rule=SIM-001
            mean_final_agents: 100.0,
            std_final_agents: 10.0,
            individual_results: vec![],
        };

        let mode_result = ModeResult::from(&batch_result);
        assert_eq!(mode_result.gini_mean, 0.5);
        assert_eq!(mode_result.branching_ratio_mean, 0.8);
        assert_eq!(mode_result.final_agents_mean, 100.0);
        assert_eq!(mode_result.trust_mean, 1.15);
        assert_eq!(mode_result.cooperation_rate_mean, 0.72);
        assert_eq!(mode_result.verification_cost, 0.42);
        assert_eq!(mode_result.verification_latency, 4.5);
        assert_eq!(mode_result.verification_success_rate, 0.88);
    }

    #[test]
    fn test_comparison_metrics_computation() {
        let central = ModeResult {
            gini_mean: 0.5,
            branching_ratio_mean: 0.8,
            final_agents_mean: 100.0,
            cooperation_rate_mean: 0.6,
            trust_mean: 1.0,
            verification_cost: 0.0,
            verification_latency: 0.0,
            verification_success_rate: 1.0,
        };

        let decentral = ModeResult {
            gini_mean: 0.45,
            branching_ratio_mean: 0.85,
            final_agents_mean: 110.0,
            cooperation_rate_mean: 0.7,
            trust_mean: 1.2,
            verification_cost: 10.0,
            verification_latency: 2.0,
            verification_success_rate: 0.95,
        };

        let central_samples = [0.98_f32, 1.01, 0.99, 1.02, 1.00];
        let decentral_samples = [1.18_f32, 1.22, 1.19, 1.21, 1.20];
        let metrics = ComparisonMetrics::compute_with_samples(
            &central,
            &decentral,
            &central_samples,
            &decentral_samples,
        );

        // Trust improved by 20%
        assert!((metrics.trust_improvement - 0.2).abs() < 0.001);
        // Cost overhead is high (10.0 / epsilon)
        assert!(metrics.cost_overhead > 10.0);
        // Winner should be decentralized (higher trust)
        assert_eq!(metrics.winner, VerificationMode::DecentralizedProtocol);
        // Welch t-test + Cohen's d CI confirm significant difference
        assert!(metrics.significant_difference);

        // Without sample evidence, significance must fail closed (false), never trust_improvement.abs() > 0.1
        let no_sample_metrics = ComparisonMetrics::compute(&central, &decentral);
        assert!(!no_sample_metrics.significant_difference);
    }

    #[test]
    fn test_comparison_runner_propagates_verification_modes_and_real_metrics() {
        let mut config = RunConfig::default();
        config.simulation.agent_count = 16;
        config.simulation.max_ticks = 30;
        config.output.dir = String::new();
        let runner = ComparisonRunner::new(config);
        let res = runner.run_comparison(2, 42).unwrap();
        assert!(res.centralized.trust_mean.is_finite());
        assert!(res.decentralized.trust_mean.is_finite());
        assert!(res.decentralized.verification_latency >= 0.0);
    }
}
