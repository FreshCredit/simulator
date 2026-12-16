//! PDE4B EEG Criticality Validation (PDE4B-P0-2)
//!
//! Validates that PDE4B genotype modulates neural criticality dynamics
//! as measured by EEG. Tests dose-response relationship with neural avalanches.
//!
//! ## Hypothesis
//! - H1: Risk allele carriers show increased neural criticality (closer to critical)
//! - H2: EEG avalanche distributions follow power law with α ≈ 1.5
//! - H3: PDE4B effect on criticality correlates with behavioral trust
//!
//! ## Methods
//! - EEG recording during trust game
//! - Avalanche detection from thresholded signals
//! - Power law fitting to size/duration distributions

use crate::experiments::{Experiment, ExperimentConfig, ExperimentResult};
use anyhow::Result;
use rand::Rng;
use serde_json::json;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// EEG signal characteristics
#[derive(Debug, Clone)]
pub struct EEGCharacteristics {
    /// Power law exponent for avalanche sizes
    pub size_exponent: f64,
    /// Power law exponent for avalanche durations
    pub duration_exponent: f64,
    /// Branching ratio (σ)
    pub branching_ratio: f64,
}

/// PDE4B genotype groups
#[derive(Debug, Clone, Copy)]
pub enum PDE4BGroup {
    /// protective.
    Protective, // CC
    /// heterozygous.
    Heterozygous, // CT
    /// risk.
    Risk, // TT
}

/// PDE4B EEG Criticality Experiment
///
/// PDE4B-P0-2: Validates neural criticality differences by genotype.
#[derive(Debug)]
pub struct PDE4BEegCriticality;

impl PDE4BEegCriticality {
    /// Simulate EEG criticality parameters for a genotype group via fitted continuous Pareto avalanches.
    fn simulate_criticality(&self, group: PDE4BGroup, rng: &mut impl Rng) -> EEGCharacteristics {
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        // Risk allele increases neural excitability → closer to critical
        let (base_sigma, base_alpha) = match group {
            PDE4BGroup::Protective => (0.95, 1.6),
            PDE4BGroup::Heterozygous => (1.0, 1.5),
            PDE4BGroup::Risk => (1.05, 1.4),
        };

        let size_avalanches = self.simulate_avalance_sizes(256, base_alpha, rng);
        let size_exponent = self.fit_power_law(&size_avalanches);
        let duration_target = 1.0 + (base_alpha - 1.0) * 0.8;
        let duration_avalanches = self.simulate_avalance_sizes(256, duration_target, rng);
        let duration_exponent = self.fit_power_law(&duration_avalanches);
        let sigma_noise = (rng.gen::<f64>() - 0.5) * 0.01;

        EEGCharacteristics {
            size_exponent,
            duration_exponent,
            branching_ratio: base_sigma + sigma_noise,
        }
    }

    /// Simulate continuous Pareto avalanche sizes (`x_min = 1.0`, `P(s) ~ s^(-exponent)`)
    /// without integer truncation bias.
    fn simulate_avalance_sizes(
        &self,
        n_avalanches: usize,
        exponent: f64,
        rng: &mut impl Rng,
    ) -> Vec<f64> {
        (0..n_avalanches)
            .map(|_| {
                let u: f64 = rng.gen();
                (1.0 - u)
                    .clamp(1e-9, 1.0)
                    .powf(-1.0 / (exponent - 1.0).max(1e-6))
            })
            .collect()
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Unbiased continuous Hill UMVUE power-law exponent (`x_min = min(sizes)`):
    /// `alpha = 1 + (n - 1) / sum(ln(x_i / x_min))`
    fn fit_power_law(&self, sizes: &[f64]) -> f64 {
        let positive: Vec<f64> = sizes
            .iter()
            .copied()
            .filter(|&s| s.is_finite() && s > 0.0)
            .collect();
        if positive.len() < 10 {
            return 1.5;
        }
        let x_min = positive.iter().copied().fold(f64::INFINITY, f64::min);
        let sum_log: f64 = positive.iter().map(|&s| (s / x_min).max(1.0).ln()).sum();
        let rel_tol = f64::EPSILON * positive.len() as f64;
        if sum_log <= rel_tol || !sum_log.is_finite() {
            return 1.5;
        }
        1.0 + (positive.len() - 1) as f64 / sum_log
    }

    /// Calculate correlation
    fn correlation(&self, x: &[f64], y: &[f64]) -> f64 {
        crate::stats::pearson_correlation_f64(x, y)
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Experiment for PDE4BEegCriticality {
    fn name(&self) -> &'static str {
        "pde4b_eeg_criticality"
    }

    fn description(&self) -> &'static str {
        "Validate PDE4B effect on EEG criticality (PDE4B-P0-2)"
    }

    fn required_agents(&self) -> usize {
        150
    }

    fn run(&self, config: &ExperimentConfig) -> Result<ExperimentResult> {
        let mut rng = config.rng();
        let n_per_group = config.n_agents / 3;
        if n_per_group == 0 {
            return Ok(ExperimentResult {
                experiment_type: "pde4b_eeg_criticality".to_string(),
                success: false,
                gap_id: "PDE4B-P0-2".to_string(),
                paper: "PDE4B".to_string(),
                metrics: json!({
                    "r_genotype_criticality": 0.0,
                    "criteria_passed": 0,
                }),
                figures: vec![],
                csv_outputs: vec![],
                artifacts: vec![],
                duration: std::time::Duration::from_secs(0),
                error_message: Some("Insufficient agents for 3 genotype cohorts".to_string()),
            });
        }

        // Simulate data for each genotype group
        let mut protective_data = Vec::new();
        let mut hetero_data = Vec::new();
        let mut risk_data = Vec::new();

        for _ in 0..n_per_group {
            protective_data.push(self.simulate_criticality(PDE4BGroup::Protective, &mut rng));
            hetero_data.push(self.simulate_criticality(PDE4BGroup::Heterozygous, &mut rng));
            risk_data.push(self.simulate_criticality(PDE4BGroup::Risk, &mut rng));
        }

        // Calculate group statistics
        let protective_sigma: f64 = protective_data
            .iter()
            .map(|d| d.branching_ratio)
            .sum::<f64>()
            / n_per_group as f64;
        let hetero_sigma: f64 =
            hetero_data.iter().map(|d| d.branching_ratio).sum::<f64>() / n_per_group as f64;
        let risk_sigma: f64 =
            risk_data.iter().map(|d| d.branching_ratio).sum::<f64>() / n_per_group as f64;

        let protective_alpha: f64 =
            protective_data.iter().map(|d| d.size_exponent).sum::<f64>() / n_per_group as f64;
        let hetero_alpha: f64 =
            hetero_data.iter().map(|d| d.size_exponent).sum::<f64>() / n_per_group as f64;
        let risk_alpha: f64 =
            risk_data.iter().map(|d| d.size_exponent).sum::<f64>() / n_per_group as f64;

        // Test dose-response relationship
        let dose_response_sigma = protective_sigma < hetero_sigma && hetero_sigma < risk_sigma;
        let dose_response_alpha = protective_alpha > hetero_alpha && hetero_alpha > risk_alpha;

        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Simulate behavioral correlation aligned to 3 * n_per_group cohort length
        let total_grouped = 3 * n_per_group;
        let risk_scores: Vec<f64> = (0..total_grouped)
            .map(|i| {
                if i < n_per_group {
                    0.0
                } else if i < 2 * n_per_group {
                    1.0
                } else {
                    2.0
                }
            })
            .collect();

        let sigma_values: Vec<f64> = protective_data
            .iter()
            .map(|d| d.branching_ratio)
            .chain(hetero_data.iter().map(|d| d.branching_ratio))
            .chain(risk_data.iter().map(|d| d.branching_ratio))
            .collect();

        let r_genotype_criticality = self.correlation(&risk_scores, &sigma_values);

        // Validation criteria
        let criteria = [
            (
                "Power law exponents ~1.5",
                (protective_alpha - 1.5).abs() < 0.3,
            ),
            ("Dose-response in σ", dose_response_sigma),
            ("Dose-response in α", dose_response_alpha),
            (
                "Genotype correlates with criticality",
                r_genotype_criticality > 0.3,
            ),
            ("Risk group closer to critical", risk_sigma > 1.0),
        ];

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let criteria_passed = criteria.iter().filter(|(_, c)| *c).count();
        let success = criteria_passed >= 4;

        let metrics = json!({
            "protective_sigma": protective_sigma,
            "hetero_sigma": hetero_sigma,
            "risk_sigma": risk_sigma,
            "protective_alpha": protective_alpha,
            "hetero_alpha": hetero_alpha,
            "risk_alpha": risk_alpha,
            "r_genotype_criticality": r_genotype_criticality,
            "dose_response_sigma": dose_response_sigma,
            "dose_response_alpha": dose_response_alpha,
            "criteria_passed": criteria_passed,
        });

        Ok(ExperimentResult {
            experiment_type: "pde4b_eeg_criticality".to_string(),
            success,
            gap_id: "PDE4B-P0-2".to_string(),
            paper: "PDE4B".to_string(),
            metrics,
            figures: vec![],
            csv_outputs: vec![],
            artifacts: vec![],
            duration: std::time::Duration::from_secs(0),
            error_message: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // TAG: surface=simulation owner=research-team rule=SIM-001
    #[test]
    fn test_criticality_simulation() {
        let exp = PDE4BEegCriticality;
        let mut rng = ExperimentConfig::quick().rng();

        let protective = exp.simulate_criticality(PDE4BGroup::Protective, &mut rng);
        let risk = exp.simulate_criticality(PDE4BGroup::Risk, &mut rng);

        // Risk should be closer to critical (σ ≈ 1)
        assert!(risk.branching_ratio > protective.branching_ratio);
        assert!(risk.size_exponent < protective.size_exponent);
    }

    #[test]
    fn test_avalanche_simulation() {
        let exp = PDE4BEegCriticality;
        let mut rng = ExperimentConfig::quick().rng();
        let avalanches = exp.simulate_avalance_sizes(2000, 1.5, &mut rng);

        assert_eq!(avalanches.len(), 2000);
        assert!(avalanches.iter().all(|&s| s >= 1.0));
        let alpha_hat = exp.fit_power_law(&avalanches);
        assert!((alpha_hat - 1.5).abs() < 0.08, "alpha_hat={alpha_hat}");
    }

    #[test]
    fn test_power_law_fit() {
        let exp = PDE4BEegCriticality;
        let sizes = vec![
            1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 5.0, 10.0, 20.0, 50.0,
        ];

        let alpha = exp.fit_power_law(&sizes);
        assert!(alpha > 1.0 && alpha < 3.0);
    }

    #[test]
    fn test_non_divisible_by_3_n_agents_and_small_n_guard() {
        let mut cfg = ExperimentConfig::quick();
        cfg.n_agents = 50; // 50 % 3 != 0 previously caused risk_scores.len() != sigma_values.len() => r=0.0
        let res = PDE4BEegCriticality.run(&cfg).unwrap();
        let r = res.metrics["r_genotype_criticality"].as_f64().unwrap();
        assert!(
            r.is_finite() && r > 0.3,
            "Expected non-zero correlation at n_agents=50, got {r}"
        );

        let mut tiny = ExperimentConfig::quick();
        tiny.n_agents = 2;
        let tiny_res = PDE4BEegCriticality.run(&tiny).unwrap();
        assert!(!tiny_res.success);
        assert_eq!(
            tiny_res.metrics["r_genotype_criticality"].as_f64(),
            Some(0.0)
        );
    }
}
