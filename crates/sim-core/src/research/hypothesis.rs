//! Hypothesis Generation System (P2-RES-2)
//!
//! Automated hypothesis generation from simulation data.

use serde::{Deserialize, Serialize};

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Hypothesis priority
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisPriority {
    /// low.
    Low,
    /// medium.
    Medium,
    /// high.
    High,
    /// critical.
    Critical,
}

/// Hypothesis status
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisStatus {
    /// generated.
    Generated,
    /// under test.
    UnderTest,
    /// supported.
    Supported,
    /// rejected.
    Rejected,
    /// inconclusive.
    Inconclusive,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// A research hypothesis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hypothesis {
    /// id.
    pub id: String,
    /// statement.
    pub statement: String,
    /// priority.
    pub priority: HypothesisPriority,
    /// status.
    pub status: HypothesisStatus,
    /// variables.
    pub variables: Vec<String>,
    /// expected relationship.
    pub expected_relationship: RelationshipType,
    /// supporting evidence.
    pub supporting_evidence: Vec<Evidence>,
    /// rejecting evidence.
    pub rejecting_evidence: Vec<Evidence>,
    /// confidence.
    pub confidence: f32,
    /// generated at.
    pub generated_at: u64,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Relationship type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationshipType {
    /// positive correlation.
    PositiveCorrelation,
    /// negative correlation.
    NegativeCorrelation,
    /// causal.
    Causal,
    /// mediated.
    Mediated,
    /// moderated.
    Moderated,
}

/// Evidence for/against hypothesis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    /// source.
    pub source: String,
    /// observation.
    pub observation: String,
    /// strength.
    pub strength: f32,
    /// timestamp.
    pub timestamp: u64,
}

/// Hypothesis generator configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HypothesisConfig {
    /// correlation threshold.
    pub correlation_threshold: f32,
    /// min observations.
    pub min_observations: usize,
    /// max hypotheses.
    pub max_hypotheses: usize,
    /// auto promote.
    pub auto_promote: bool,
    /// Benjamini-Hochberg false discovery rate level $q \in (0, 1)$.
    #[serde(default = "default_fdr_q")]
    pub fdr_q: f32,
    /// Assumed effective sample size $n$ when caller passes summary correlations without explicit $n$.
    #[serde(default = "default_sample_size")]
    pub sample_size: usize,
    /// Use Benjamini-Yekutieli (2001) harmonic correction for arbitrarily dependent test matrices.
    #[serde(default)]
    pub fdr_arbitrary_dependence: bool,
}

const fn default_fdr_q() -> f32 {
    0.05
}

const fn default_sample_size() -> usize {
    30
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for HypothesisConfig {
    fn default() -> Self {
        Self {
            correlation_threshold: 0.3,
            min_observations: 5,
            max_hypotheses: 100,
            auto_promote: true,
            fdr_q: 0.05,
            sample_size: 30,
            fdr_arbitrary_dependence: false,
        }
    }
}

/// Hypothesis generator engine
#[derive(Debug, Clone)]
pub struct HypothesisGenerator {
    /// config.
    pub config: HypothesisConfig,
    /// hypotheses.
    pub hypotheses: Vec<Hypothesis>,
    /// observation count.
    pub observation_count: u64,
}

impl HypothesisGenerator {
    #[must_use]
    /// new.
    pub const fn new(config: HypothesisConfig) -> Self {
        Self {
            config,
            hypotheses: Vec::new(),
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            observation_count: 0,
        }
    }

    /// Generate hypotheses from correlation matrix with Benjamini-Hochberg FDR control.
    pub fn generate_from_correlations(
        &mut self,
        correlations: &[(String, String, f32)],
        tick: u64,
    ) -> Vec<Hypothesis> {
        let n = self.config.sample_size.max(4);
        self.generate_from_correlations_with_n(correlations, tick, n)
    }

    /// Exact two-tailed Student-$t$ p-value in `f64` for Pearson correlation $r$ at sample size $n \ge 4$.
    #[must_use]
    pub fn correlation_p_value_f64(r: f64, n: usize) -> f64 {
        if !r.is_finite() || n < 4 {
            return 1.0;
        }
        let r_abs = r.abs();
        if r_abs >= 1.0 - 1e-15 {
            return 0.0;
        }
        let df = (n - 2) as f64;
        let t_sq = df * (r_abs * r_abs) / (1.0 - r_abs * r_abs);
        crate::wetlab_calibration::f_distribution_p_value(t_sq, 1.0, df)
    }

    /// Exact two-tailed Student-$t$ p-value for Pearson correlation $r$ at sample size $n \ge 4$ via $T^2 \sim F(1, n-2)$.
    #[must_use]
    pub fn correlation_p_value(r: f32, n: usize) -> f32 {
        Self::correlation_p_value_f64(f64::from(r), n) as f32
    }

    /// Generate hypotheses from correlations with sample-size p-values & BH/BY FDR control.
    pub fn generate_from_correlations_with_n(
        &mut self,
        correlations: &[(String, String, f32)],
        tick: u64,
        sample_size: usize,
    ) -> Vec<Hypothesis> {
        // Selective-inference invariant: compute exact f64 p-values and BH/BY adjusted q-values
        // across the FULL family of tested finite correlations BEFORE thresholding |r| >= correlation_threshold.
        let finite_all: Vec<(&String, &String, f32, f64)> = correlations
            .iter()
            .filter(|(_, _, corr)| corr.is_finite())
            .map(|(a, b, corr)| {
                (
                    a,
                    b,
                    *corr,
                    Self::correlation_p_value_f64(f64::from(*corr), sample_size),
                )
            })
            .collect();
        let m = finite_all.len();
        if m == 0 {
            return Vec::new();
        }
        let q_fdr = f64::from(self.config.fdr_q.clamp(1e-6, 0.99));
        let p_f64: Vec<f64> = finite_all.iter().map(|v| v.3).collect();
        let q_vals_f64: Vec<f64> = if self.config.fdr_arbitrary_dependence {
            crate::wetlab_calibration::benjamini_yekutieli_q_values(&p_f64)
        } else {
            let mut ord: Vec<usize> = (0..m).collect();
            ord.sort_by(|&a, &b| p_f64[a].total_cmp(&p_f64[b]));
            let mut out = vec![1.0_f64; m];
            let mut run = 1.0_f64;
            for (idx, &ci) in ord.iter().enumerate().rev() {
                run = run.min((p_f64[ci] * (m as f64) / ((idx + 1) as f64)).min(1.0));
                out[ci] = run;
            }
            out
        };
        let mut order: Vec<usize> = (0..m).collect();
        order.sort_by(|&a, &b| p_f64[a].total_cmp(&p_f64[b]));
        let mut new_hypotheses = Vec::new();
        for &cand_idx in &order {
            let (var_a, var_b, corr, _p) = finite_all[cand_idx];
            if corr.abs() < self.config.correlation_threshold || q_vals_f64[cand_idx] > q_fdr {
                continue;
            }
            let relationship = if corr > 0.0 {
                RelationshipType::PositiveCorrelation
            } else {
                RelationshipType::NegativeCorrelation
            };
            let hypothesis = Hypothesis {
                id: format!("H{}", self.observation_count),
                statement: format!(
                    "{var_a} is {} correlated with {var_b}",
                    if corr > 0.0 {
                        "positively"
                    } else {
                        "negatively"
                    }
                ),
                priority: self.priority_from_correlation(corr.abs()),
                status: HypothesisStatus::Generated,
                variables: vec![var_a.clone(), var_b.clone()],
                expected_relationship: relationship,
                supporting_evidence: vec![],
                rejecting_evidence: vec![],
                confidence: (1.0 - q_vals_f64[cand_idx] as f32).clamp(0.0, 1.0),
                generated_at: tick,
            };
            self.observation_count += 1;
            new_hypotheses.push(hypothesis);
        }

        self.hypotheses.extend(new_hypotheses.clone());
        if self.hypotheses.len() > self.config.max_hypotheses {
            self.hypotheses.sort_by(|a, b| {
                b.priority
                    .cmp(&a.priority)
                    .then_with(|| b.confidence.total_cmp(&a.confidence))
                    .then_with(|| a.id.cmp(&b.id))
            });
            self.hypotheses.truncate(self.config.max_hypotheses);
        }
        new_hypotheses
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate causal hypotheses from temporal patterns
    pub fn generate_causal_hypotheses(
        &mut self,
        temporal_patterns: &[(String, String, f32)],
        tick: u64,
    ) -> Vec<Hypothesis> {
        let mut new_hypotheses = Vec::new();

        for (cause, effect, strength) in temporal_patterns {
            if !strength.is_finite() || *strength < self.config.correlation_threshold {
                continue;
            }

            let hypothesis = Hypothesis {
                id: format!("H{}", self.observation_count),
                statement: format!("{cause} causally influences {effect}"),
                priority: self.priority_from_correlation(*strength),
                status: HypothesisStatus::Generated,
                variables: vec![cause.clone(), effect.clone()],
                expected_relationship: RelationshipType::Causal,
                supporting_evidence: vec![],
                rejecting_evidence: vec![],
                confidence: *strength,
                generated_at: tick,
            };
            self.observation_count += 1;

            new_hypotheses.push(hypothesis);
        }

        self.hypotheses.extend(new_hypotheses.clone());

        if self.hypotheses.len() > self.config.max_hypotheses {
            self.hypotheses.sort_by(|a, b| {
                b.priority
                    .cmp(&a.priority)
                    .then_with(|| b.confidence.total_cmp(&a.confidence))
                    .then_with(|| a.id.cmp(&b.id))
            });
            self.hypotheses.truncate(self.config.max_hypotheses);
        }

        new_hypotheses
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Add evidence to a hypothesis
    pub fn add_evidence(
        &mut self,
        hypothesis_id: &str,
        evidence: Evidence,
        supports: bool,
    ) -> Option<()> {
        if !evidence.strength.is_finite() {
            return None;
        }
        let min_obs = self.config.min_observations;
        let auto_promote = self.config.auto_promote;
        let hypothesis = self.hypotheses.iter_mut().find(|h| h.id == hypothesis_id)?;

        if supports {
            hypothesis.supporting_evidence.push(evidence);
        } else {
            hypothesis.rejecting_evidence.push(evidence);
        }

        let total = hypothesis.supporting_evidence.len() + hypothesis.rejecting_evidence.len();
        if total > 0 {
            let support_weight: f32 = hypothesis
                .supporting_evidence
                .iter()
                .map(|e| e.strength.max(0.0))
                .sum();
            let reject_weight: f32 = hypothesis
                .rejecting_evidence
                .iter()
                .map(|e| e.strength.max(0.0))
                .sum();
            let total_weight = support_weight + reject_weight;
            let support_score = if total_weight > 1e-6 {
                support_weight / total_weight
            } else {
                hypothesis.supporting_evidence.len() as f32 / total as f32
            };
            hypothesis.confidence = support_score;

            if auto_promote {
                hypothesis.status = if total < min_obs {
                    HypothesisStatus::UnderTest
                } else if hypothesis.confidence > 0.8 {
                    HypothesisStatus::Supported
                } else if hypothesis.confidence < 0.2 {
                    HypothesisStatus::Rejected
                } else {
                    HypothesisStatus::Inconclusive
                };
            }
        }

        Some(())
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Get high priority hypotheses
    #[must_use]
    pub fn high_priority(&self) -> Vec<&Hypothesis> {
        self.hypotheses
            .iter()
            .filter(|h| {
                matches!(
                    h.priority,
                    HypothesisPriority::High | HypothesisPriority::Critical
                )
            })
            .collect()
    }

    /// Get supported hypotheses ready for publication
    #[must_use]
    pub fn publication_ready(&self) -> Vec<&Hypothesis> {
        self.hypotheses
            .iter()
            .filter(|h| h.status == HypothesisStatus::Supported && h.confidence > 0.85)
            .collect()
    }

    fn priority_from_correlation(&self, corr: f32) -> HypothesisPriority {
        if !corr.is_finite() {
            return HypothesisPriority::Low;
        }
        if corr > 0.8 {
            HypothesisPriority::Critical
        } else if corr > 0.6 {
            HypothesisPriority::High
        } else if corr > 0.4 {
            HypothesisPriority::Medium
        } else {
            HypothesisPriority::Low
        }
    }
}

impl Default for HypothesisGenerator {
    fn default() -> Self {
        Self::new(HypothesisConfig::default())
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Hypothesis test result
#[derive(Debug, Clone)]
pub struct HypothesisTestResult {
    /// hypothesis id.
    pub hypothesis_id: String,
    /// p value.
    pub p_value: f32,
    /// effect size.
    pub effect_size: f32,
    /// sample size.
    pub sample_size: usize,
    /// conclusion.
    pub conclusion: TestConclusion,
}

/// Test conclusion
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestConclusion {
    /// support.
    Support,
    /// reject.
    Reject,
    /// inconclusive.
    Inconclusive,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TAG: surface=simulation owner=platform-team rule=GENERAL-001
    fn test_generate_from_correlations() {
        let mut generator = HypothesisGenerator::default();

        let correlations = vec![
            ("trust".to_string(), "cooperation".to_string(), 0.75),
            ("diversity".to_string(), "performance".to_string(), -0.4),
        ];

        let hypotheses = generator.generate_from_correlations(&correlations, 0);

        assert_eq!(hypotheses.len(), 2);
        assert!(hypotheses
            .iter()
            .any(|h| h.variables.contains(&"trust".to_string())));
    }

    #[test]
    fn test_nan_correlation_rejected() {
        let mut generator = HypothesisGenerator::default();
        let correlations = vec![
            ("var_nan".to_string(), "var_b".to_string(), f32::NAN),
            ("var_inf".to_string(), "var_b".to_string(), f32::INFINITY),
        ];
        let hypotheses = generator.generate_from_correlations(&correlations, 0);
        assert!(hypotheses.is_empty());
    }

    #[test]
    fn test_selective_inference_fdr_uses_total_tested_family_size() {
        let mut generator = HypothesisGenerator::new(HypothesisConfig {
            correlation_threshold: 0.40,
            fdr_q: 0.05,
            ..Default::default()
        });
        let mut correlations: Vec<(String, String, f32)> = (0..99)
            .map(|i| (format!("n{i}"), "target".to_string(), 0.05))
            .collect();
        // At n=30, r=0.42 has raw p ~ 0.021 (< 0.05 individually, but q = 1.0 under M=100).
        correlations.push(("spurious".to_string(), "target".to_string(), 0.42));
        let hypotheses = generator.generate_from_correlations_with_n(&correlations, 0, 30);
        assert!(
            hypotheses.is_empty(),
            "BH FDR must adjust by total tested family M=100 rather than post-filter m=1: {hypotheses:?}"
        );
    }

    #[test]
    fn test_add_evidence() {
        let mut generator = HypothesisGenerator::default();

        let correlations = vec![("A".to_string(), "B".to_string(), 0.8)];
        generator.generate_from_correlations(&correlations, 0);

        generator.add_evidence(
            "H0",
            Evidence {
                source: "test".to_string(),
                observation: "positive correlation observed".to_string(),
                strength: 0.9,
                timestamp: 1,
            },
            true,
        );

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let h = &generator.hypotheses[0];
        assert_eq!(h.supporting_evidence.len(), 1);
    }

    #[test]
    fn test_publication_ready() {
        let mut generator = HypothesisGenerator::default();

        let correlations = vec![("A".to_string(), "B".to_string(), 0.9)];
        generator.generate_from_correlations(&correlations, 0);

        for i in 0..5 {
            generator.add_evidence(
                "H0",
                Evidence {
                    source: "exp".to_string(),
                    observation: format!("obs{i}"),
                    strength: 0.9,
                    timestamp: i as u64,
                },
                true,
            );
        }

        let ready = generator.publication_ready();
        assert!(!ready.is_empty());
    }

    #[test]
    fn test_bh_fdr_suppresses_white_noise_multiplicity() {
        let mut generator = HypothesisGenerator::default();
        // 190 null/weak pairs (|r| ~ 0.31, p ~ 0.33 at n=12) should yield 0 BH-FDR promotions
        let mut null_pairs = Vec::new();
        for i in 0..20usize {
            for j in (i + 1)..20usize {
                let sign = if (i + j) % 2 == 0 { 1.0 } else { -1.0 };
                null_pairs.push((format!("v{i}"), format!("v{j}"), sign * 0.31_f32));
            }
        }
        let promoted = generator.generate_from_correlations_with_n(&null_pairs, 0, 12);
        assert!(
            promoted.is_empty(),
            "BH-FDR must suppress white-noise correlation multiplicity, got {} false positives",
            promoted.len()
        );
        // Exact T^2 ~ F(1, 2) calibration at n=4 (df=2): t_0.975,2 = sqrt(4*r^2/(1-r^2)) -> r = 0.950000 => p = 0.0500
        let p_exact = HypothesisGenerator::correlation_p_value(0.95, 4);
        assert!(
            (p_exact - 0.05).abs() < 5e-4,
            "expected exact p ~ 0.05 at n=4, r=0.95, got {p_exact}"
        );
    }
}
