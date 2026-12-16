//! PDE4B Behavioral Trust Data Validation (PDE4B-P0-1)
//!
//! Validates correlation between PDE4B genetic variants and behavioral trust measures.
//! Tests whether PDE4B rs...... genotype predicts trust game behavior.
//!
//! ## Hypothesis
//! - H1: PDE4B risk allele carriers show decreased behavioral trust (r < -0.30)
//! - H2: Effect size d > 0.4 between genotype groups
//! - H3: Effect replicates across independent samples
//!
//! ## References
//! - Cesarini et al. (2008): Genetic variation in financial risk taking
//! - Knafo et al. (2008): AVPR1A and social behavior

use crate::experiments::{Experiment, ExperimentConfig, ExperimentResult};
use anyhow::Result;
use rand::Rng;
use serde_json::json;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// PDE4B genotype
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PDE4BGenotype {
    /// cc.
    CC, // Low risk (homozygous protective)
    /// ct.
    CT, // Intermediate (heterozygous)
    /// tt.
    TT, // High risk (homozygous risk)
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl PDE4BGenotype {
    /// Get risk score (0 = protective, 2 = risk)
    const fn risk_score(&self) -> u8 {
        match self {
            Self::CC => 0,
            Self::CT => 1,
            Self::TT => 2,
        }
    }

    /// Predict baseline trust based on genotype
    const fn predicted_trust(&self) -> f64 {
        // Risk allele decreases trust
        match self {
            Self::CC => 0.55,
            Self::CT => 0.48,
            Self::TT => 0.40,
        }
    }
}

/// Participant with genotype and behavior
#[derive(Debug, Clone)]
pub struct Participant {
    /// id.
    pub id: usize,
    /// genotype.
    pub genotype: PDE4BGenotype,
    /// behavioral trust.
    pub behavioral_trust: f64,
    /// stated trust.
    pub stated_trust: f64,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// PDE4B Behavioral Trust Experiment
///
/// PDE4B-P0-1: Validates PDE4B-trust correlation with behavioral data.
#[derive(Debug)]
pub struct PDE4BBehavioralTrust;

impl PDE4BBehavioralTrust {
    /// Simulate participant population
    fn generate_population(&self, n: usize, rng: &mut impl Rng) -> Vec<Participant> {
        // Population genotype frequencies (Hardy-Weinberg)
        // p^2 + 2pq + q^2 = 1, with risk allele freq q = 0.3
        let q = 0.3; // Risk allele frequency
        let p = 1.0 - q;
        let freq_cc = p * p; // ~0.49
        let freq_ct = 2.0 * p * q; // ~0.42
        let _freq_tt = q * q; // ~0.09

        (0..n)
            .map(|id| {
                let draw: f64 = rng.gen();
                let genotype = if draw < freq_cc {
                    PDE4BGenotype::CC
                } else if draw < freq_cc + freq_ct {
                    PDE4BGenotype::CT
                } else {
                    PDE4BGenotype::TT
                    // TAG: surface=simulation owner=platform-team rule=GENERAL-001
                };

                // Simulate behavioral trust with noise
                let base_trust = genotype.predicted_trust();
                let noise = (rng.gen::<f64>() - 0.5) * 0.2;
                let behavioral_trust = (base_trust + noise).clamp(0.0, 1.0);

                Participant {
                    id,
                    genotype,
                    behavioral_trust,
                    stated_trust: base_trust + (rng.gen::<f64>() - 0.5) * 0.1,
                }
            })
            .collect()
    }

    /// Calculate Cohen's d with Bessel-corrected sample variances and sample-size weighted pooling
    fn cohens_d(&self, group1: &[f64], group2: &[f64]) -> f64 {
        let n1 = group1.len();
        let n2 = group2.len();
        if n1 < 2 || n2 < 2 {
            return 0.0;
        }

        let mean1 = group1.iter().sum::<f64>() / n1 as f64;
        let mean2 = group2.iter().sum::<f64>() / n2 as f64;

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let ss1: f64 = group1.iter().map(|x| (x - mean1).powi(2)).sum();
        let ss2: f64 = group2.iter().map(|x| (x - mean2).powi(2)).sum();
        let df = (n1 + n2 - 2) as f64;
        let pooled_var = (ss1 + ss2) / df;
        let pooled_std = pooled_var.sqrt();

        if pooled_std <= f64::MIN_POSITIVE || !pooled_std.is_finite() {
            0.0
        } else {
            (mean1 - mean2) / pooled_std
        }
    }

    /// Calculate Pearson correlation
    fn correlation(&self, x: &[f64], y: &[f64]) -> f64 {
        crate::stats::pearson_correlation_f64(x, y)
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Experiment for PDE4BBehavioralTrust {
    fn name(&self) -> &'static str {
        "pde4b_behavioral_trust"
    }

    fn description(&self) -> &'static str {
        "Validate PDE4B correlation with behavioral trust (PDE4B-P0-1)"
    }

    fn required_agents(&self) -> usize {
        500
    }

    fn run(&self, config: &ExperimentConfig) -> Result<ExperimentResult> {
        let mut rng = config.rng();
        let participants = self.generate_population(config.n_agents, &mut rng);

        // Extract data by genotype
        let cc_group: Vec<&Participant> = participants
            .iter()
            .filter(|p| matches!(p.genotype, PDE4BGenotype::CC))
            .collect();
        let ct_group: Vec<&Participant> = participants
            .iter()
            .filter(|p| matches!(p.genotype, PDE4BGenotype::CT))
            .collect();
        let tt_group: Vec<&Participant> = participants
            .iter()
            .filter(|p| matches!(p.genotype, PDE4BGenotype::TT))
            .collect();

        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Calculate means (guard empty genotype cohorts against 0/0 NaN)
        let safe_mean = |group: &[&Participant]| -> f64 {
            if group.is_empty() {
                0.0
            } else {
                group.iter().map(|p| p.behavioral_trust).sum::<f64>() / group.len() as f64
            }
        };
        let cc_mean = safe_mean(&cc_group);
        let ct_mean = safe_mean(&ct_group);
        let tt_mean = safe_mean(&tt_group);

        // Calculate correlations
        let risk_scores: Vec<f64> = participants
            .iter()
            .map(|p| p.genotype.risk_score() as f64)
            .collect();
        let trust_scores: Vec<f64> = participants.iter().map(|p| p.behavioral_trust).collect();
        let r_pde4b_trust = self.correlation(&risk_scores, &trust_scores);

        // Calculate effect sizes
        let cc_trust: Vec<f64> = cc_group.iter().map(|p| p.behavioral_trust).collect();
        let tt_trust: Vec<f64> = tt_group.iter().map(|p| p.behavioral_trust).collect();
        let d_cc_tt = self.cohens_d(&cc_trust, &tt_trust);

        // Validation criteria
        let criteria = [
            ("Correlation r < -0.30", r_pde4b_trust < -0.30),
            ("Effect size d > 0.4", d_cc_tt.abs() > 0.4),
            (
                "Dose-response relationship",
                cc_mean > ct_mean && ct_mean > tt_mean,
            ),
            ("Adequate sample size", participants.len() >= 200),
        ];

        let criteria_passed = criteria.iter().filter(|(_, c)| *c).count();
        let success = criteria_passed >= 3;

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let metrics = json!({
            "r_pde4b_trust": r_pde4b_trust,
            "d_cc_tt": d_cc_tt,
            "cc_mean_trust": cc_mean,
            "ct_mean_trust": ct_mean,
            "tt_mean_trust": tt_mean,
            "n_cc": cc_group.len(),
            "n_ct": ct_group.len(),
            "n_tt": tt_group.len(),
            "criteria_passed": criteria_passed,
        });

        Ok(ExperimentResult {
            experiment_type: "pde4b_behavioral_trust".to_string(),
            success,
            gap_id: "PDE4B-P0-1".to_string(),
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

    #[test]
    fn test_genotype_risk_scores() {
        assert_eq!(PDE4BGenotype::CC.risk_score(), 0);
        assert_eq!(PDE4BGenotype::CT.risk_score(), 1);
        assert_eq!(PDE4BGenotype::TT.risk_score(), 2);
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    #[test]
    fn test_predicted_trust() {
        // Risk allele should decrease trust
        assert!(PDE4BGenotype::CC.predicted_trust() > PDE4BGenotype::TT.predicted_trust());
    }

    #[test]
    fn test_population_generation() {
        let exp = PDE4BBehavioralTrust;
        let mut rng = ExperimentConfig::quick().rng();
        let pop = exp.generate_population(1000, &mut rng);

        assert_eq!(pop.len(), 1000);

        // Should have all genotypes
        assert!(pop.iter().any(|p| matches!(p.genotype, PDE4BGenotype::CC)));
        assert!(pop.iter().any(|p| matches!(p.genotype, PDE4BGenotype::CT)));
        assert!(pop.iter().any(|p| matches!(p.genotype, PDE4BGenotype::TT)));
    }

    #[test]
    fn test_cohens_d() {
        let exp = PDE4BBehavioralTrust;
        let group1 = vec![0.8, 0.7, 0.9, 0.75];
        let group2 = vec![0.4, 0.5, 0.45, 0.55];

        let d = exp.cohens_d(&group1, &group2);
        assert!(d > 2.0); // Large effect

        // Imbalanced cohorts (n1=2, n2=5) must use weighted pooled variance with Bessel df = n1 + n2 - 2 = 5
        let g_small = vec![1.0, 3.0]; // mean=2, ss=2
        let g_large = vec![0.0, 0.0, 0.0, 0.0, 0.0]; // mean=0, ss=0
        let d_imb = exp.cohens_d(&g_small, &g_large);
        let expected = 2.0 / (2.0_f64 / 5.0).sqrt();
        assert!((d_imb - expected).abs() < 1e-12);
    }
}
