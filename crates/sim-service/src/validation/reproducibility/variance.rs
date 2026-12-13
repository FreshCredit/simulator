//! Variance Estimation for Reproducibility Analysis
//!
//! Tools for estimating variance components and required replication counts.

use crate::validation::power::{
    calculator::PowerCalculator,
    types::{PowerAnalysisConfig, StatisticalTest},
};

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Variance estimator for reproducibility analysis
#[derive(Debug)]
pub struct VarianceEstimator;

impl VarianceEstimator {
    /// Create new variance estimator
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Calculate required number of replications to achieve target CV
    ///
    /// Uses the formula: `n_target` = `n_observed` * (`CV_observed` / `CV_target)^2`
    #[must_use]
    pub fn required_replications(
        &self,
        observed_cv: f64,
        observed_n: usize,
        target_cv: f64,
    ) -> usize {
        if !observed_cv.is_finite()
            || !target_cv.is_finite()
            || observed_cv < 0.0
            || target_cv <= 0.0
            || observed_n == 0
        {
            return observed_n.max(30);
        }
        if observed_cv == 0.0 {
            return observed_n;
        }

        let ratio = observed_cv / target_cv;
        let raw = (observed_n as f64) * ratio.powi(2);
        let required = if !raw.is_finite() || raw >= 1000.0 {
            1000
        } else {
            raw.ceil().clamp(0.0, 1000.0) as usize
        };
        required.min(1000).max(observed_n) // Cap at 1000, ensure minimum is observed_n
    }

    /// Calculate exact two-sided one-sample Student-$t$ statistical power via `PowerCalculator`.
    #[must_use]
    pub fn calculate_power(
        &self,
        effect_size: f64,
        std_dev: f64,
        sample_size: usize,
        alpha: f64,
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
    ) -> f64 {
        if !effect_size.is_finite() || !std_dev.is_finite() || std_dev <= 0.0 || sample_size == 0 {
            return 0.0;
        }
        let alpha = alpha.clamp(1e-12, 1.0 - 1e-12);
        if sample_size < 2 {
            return alpha;
        }
        let mut cfg = PowerAnalysisConfig {
            test: StatisticalTest::TTestOneSample,
            alpha,
            one_tailed: false,
            ..PowerAnalysisConfig::default()
        };
        cfg.effect_size.magnitude = (effect_size / std_dev).abs();
        PowerCalculator::new()
            .calculate_power(&cfg, sample_size)
            .power
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for VarianceEstimator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_required_replications() {
        let estimator = VarianceEstimator::new();

        // If observed CV is 10% and we want 5%, we need 4x more replications
        let required = estimator.required_replications(0.10, 30, 0.05);
        assert_eq!(required, 120);

        // If CV is already at target, keep current
        let required = estimator.required_replications(0.10, 30, 0.10);
        assert_eq!(required, 30);
    }

    #[test]
    fn test_calculate_power() {
        let estimator = VarianceEstimator::new();

        // Large effect size should give high power
        let power = estimator.calculate_power(1.0, 1.0, 100, 0.05);
        assert!(power > 0.9, "Expected high power, got {power}");

        // Small effect size with small sample should give low power
        let power = estimator.calculate_power(0.1, 1.0, 10, 0.05);
        assert!(power < 0.5, "Expected low power, got {power}");
    }
    #[test]
    fn test_calculate_power_symmetric_negative() {
        let estimator = VarianceEstimator::new();
        let pos_power = estimator.calculate_power(1.0, 1.0, 100, 0.05);
        let neg_power = estimator.calculate_power(-1.0, 1.0, 100, 0.05);
        assert!(
            (pos_power - neg_power).abs() < 1e-6,
            "Power must be symmetric for two-sided tests"
        );
    }

    #[test]
    fn test_calculate_power_null_hypothesis_equals_alpha() {
        let estimator = VarianceEstimator::new();
        let alpha = 0.05;
        let power_null = estimator.calculate_power(0.0, 1.0, 100, alpha);
        assert!(
            (power_null - alpha).abs() < 1e-4,
            "Two-sided power under null effect must equal alpha ({alpha}), got {power_null}"
        );
    }

    #[test]
    fn test_calculate_power_small_sample_uses_exact_noncentral_t() {
        let estimator = VarianceEstimator::new();
        // n=4 (df=3), d=1.0, alpha=0.05: exact noncentral-t power = 0.2887524 (normal gives ~0.5160)
        let p4 = estimator.calculate_power(1.0, 1.0, 4, 0.05);
        assert!(
            (p4 - 0.288_752_4).abs() < 1e-4,
            "Small-sample variance power must use exact non-central t (got {p4})"
        );
    }

    #[test]
    fn test_required_replications_handles_zero_and_non_finite_cv() {
        let estimator = VarianceEstimator::new();
        assert_eq!(estimator.required_replications(0.0, 10, 0.05), 10);
        assert_eq!(estimator.required_replications(f64::NAN, 10, 0.05), 30);
        assert_eq!(estimator.required_replications(0.2, 10, f64::INFINITY), 30);
    }
}
