//! Stability Analysis for Reproducibility Validation
//!
//! Core analysis engine for assessing result stability across random seeds.

use std::collections::HashMap;

use super::types::{
    ConvergenceStatus, MetricReport, ReplicationResult, ReproducibilityConfig,
    ReproducibilityReport, ReproducibilityResult, StabilityLevel,
};

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Analyzer for stability across replications
#[derive(Debug)]
pub struct StabilityAnalyzer {
    config: ReproducibilityConfig,
}

fn student_t_crit_95(df: usize) -> f64 {
    if df == 0 {
        return crate::validation::meta::dist::z_critical(0.95);
    }
    crate::validation::meta::dist::student_t_quantile(0.975, df as f64)
}

fn compute_iqr_outlier_indices(indexed_values: &[(usize, f64)]) -> Vec<usize> {
    if indexed_values.len() < 4 {
        return Vec::new();
    }
    let mut sorted_values: Vec<f64> = indexed_values.iter().map(|&(_, v)| v).collect();
    sorted_values.sort_by(f64::total_cmp);
    let compute_quantile = |q: f64| -> f64 {
        let index = q * (sorted_values.len() - 1) as f64;
        let lo = index.floor() as usize;
        let hi = index.ceil() as usize;
        let frac = index - lo as f64;
        sorted_values[lo] * (1.0 - frac) + sorted_values[hi] * frac
    };
    let q1 = compute_quantile(0.25);
    let q3 = compute_quantile(0.75);
    let iqr = q3 - q1;
    let lower_bound = q1 - 1.5 * iqr;
    let upper_bound = q3 + 1.5 * iqr;
    indexed_values
        .iter()
        .filter(|&&(_, v)| v < lower_bound || v > upper_bound)
        .map(|&(orig_idx, _)| orig_idx)
        .collect()
}

fn compute_continuous_stability_score(avg_cv: f64, threshold: f64, has_metrics: bool) -> f64 {
    if !has_metrics || !avg_cv.is_finite() {
        return 0.0;
    }
    let eff_thresh = threshold.max(1e-6);
    if avg_cv <= eff_thresh {
        (1.0 - 0.5 * (avg_cv / eff_thresh)).clamp(0.0, 1.0)
    } else {
        (0.5 * (eff_thresh / avg_cv)).clamp(0.0, 0.5)
    }
}

fn collect_finite_metric_values(results: &[ReplicationResult], metric: &str) -> Vec<f64> {
    results
        .iter()
        .filter(|r| r.success)
        .filter_map(|r| r.metrics.get(metric).copied())
        .filter(|v| v.is_finite())
        .collect()
}

fn compute_welch_tost_df(var_a: f64, n_a: f64, var_b: f64, n_b: f64, se_sq: f64) -> f64 {
    let t1 = var_a / n_a;
    let t2 = var_b / n_b;
    let df_den = (t1 * t1) / (n_a - 1.0) + (t2 * t2) / (n_b - 1.0);
    let se_sq_sq = se_sq * se_sq;
    if df_den > f64::EPSILON * se_sq_sq && df_den > f64::MIN_POSITIVE {
        se_sq_sq / df_den
    } else {
        n_a + n_b - 2.0
    }
}

/// Compute $L_\infty$-equilibrated `(mean, std, cv)` without overflow or underflow across `[1e-300, 1e300]`.
fn linf_mean_std_cv(values: &[f64]) -> (f64, f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let max_abs = values.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    if !max_abs.is_finite() {
        return (0.0, 0.0, 0.0);
    }
    if max_abs == 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let n = values.len() as f64;
    let inv = 1.0 / max_abs;
    let u_mean = values.iter().map(|&v| v * inv).sum::<f64>() / n;
    let denom = (values.len().saturating_sub(1)).max(1) as f64;
    let u_var = values
        .iter()
        .map(|&v| (v * inv - u_mean).powi(2))
        .sum::<f64>()
        / denom;
    let u_std = u_var.sqrt();
    let mean = u_mean * max_abs;
    let std = u_std * max_abs;
    let eps_floor = f64::EPSILON * 16.0;
    let cv = if !u_mean.is_finite() || !u_std.is_finite() {
        0.0
    } else if u_mean.abs() <= eps_floor {
        if u_std <= eps_floor {
            0.0
        } else {
            10.0
        }
    } else {
        (u_std / u_mean.abs()).clamp(0.0, 10.0)
    };
    (mean, std, cv)
}

impl StabilityAnalyzer {
    /// Create new stability analyzer
    #[must_use]
    pub const fn new(config: ReproducibilityConfig) -> Self {
        Self { config }
    }

    /// Compute descriptive statistics for a single metric, preserving original replication indices.
    fn compute_metric_statistics(
        &self,
        indexed_values: &[(usize, f64)],
    ) -> (f64, f64, f64, f64, f64, Vec<usize>, f64) {
        if indexed_values.is_empty() {
            return (0.0, 0.0, 0.0, 0.0, 0.0, Vec::new(), 1.0);
        }
        let values: Vec<f64> = indexed_values.iter().map(|&(_, v)| v).collect();
        let (mean, std, cv) = linf_mean_std_cv(&values);

        let se = std / (values.len() as f64).sqrt();
        let margin = student_t_crit_95(values.len().saturating_sub(1)) * se;
        let outliers = compute_iqr_outlier_indices(indexed_values);
        let r_hat = self.calculate_r_hat(&values);

        (mean, std, cv, mean - margin, mean + margin, outliers, r_hat)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Analyze replication results for stability
    #[must_use]
    pub fn analyze(&self, results: &[ReplicationResult]) -> ReproducibilityResult {
        let successful: Vec<_> = results.iter().filter(|r| r.success).collect();

        if successful.is_empty() {
            return ReproducibilityResult {
                is_stable: false,
                stability_score: 0.0,
                coefficient_of_variation: HashMap::new(),
                mean_values: HashMap::new(),
                std_dev_values: HashMap::new(),
                confidence_intervals_95: HashMap::new(),
                outliers: HashMap::new(),
                convergence: ConvergenceStatus {
                    has_converged: false,
                    replication_at_convergence: None,
                    r_hat: HashMap::new(),
                },
                recommendations: vec![
                    "No successful replications found. Minimum 2 replications required for stability analysis."
                        .to_string(),
                ],
            };
        }

        // Collect all metric names
        let mut metric_names: Vec<_> = successful
            .iter()
            .flat_map(|r| r.metrics.keys().cloned())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        metric_names.sort();

        let mut cv_map = HashMap::new();
        let mut mean_map = HashMap::new();
        let mut std_map = HashMap::new();
        let mut ci_map = HashMap::new();
        let mut outliers_map = HashMap::new();
        let mut r_hat_map = HashMap::new();

        for metric in &metric_names {
            let indexed_values: Vec<(usize, f64)> = successful
                .iter()
                .filter_map(|r| {
                    r.metrics
                        .get(metric)
                        .copied()
                        .filter(|v| v.is_finite())
                        .map(|v| (r.index, v))
                })
                .collect();

            if indexed_values.len() < 2 {
                continue;
            }

            let (mean, std, cv, ci_lower, ci_upper, outliers, r_hat) =
                self.compute_metric_statistics(&indexed_values);

            cv_map.insert(metric.clone(), cv);
            mean_map.insert(metric.clone(), mean);
            std_map.insert(metric.clone(), std);
            ci_map.insert(metric.clone(), (ci_lower, ci_upper));
            outliers_map.insert(metric.clone(), outliers);
            r_hat_map.insert(metric.clone(), r_hat);
        }

        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Calculate overall stability score
        let avg_cv = if cv_map.is_empty() {
            0.0
        } else {
            cv_map.values().sum::<f64>() / cv_map.len() as f64
        };

        let is_stable = !cv_map.is_empty() && avg_cv < self.config.stability_threshold;
        let stability_score = compute_continuous_stability_score(
            avg_cv,
            self.config.stability_threshold,
            !cv_map.is_empty(),
        );

        // Check convergence
        let has_converged = !r_hat_map.is_empty() && r_hat_map.values().all(|&r| r < 1.05);
        let replication_at_convergence = if has_converged {
            Some(successful.len())
        } else {
            None
        };

        // Generate recommendations
        let recommendations = self.generate_recommendations(&cv_map, &r_hat_map, &outliers_map);

        ReproducibilityResult {
            is_stable,
            stability_score,
            coefficient_of_variation: cv_map,
            mean_values: mean_map,
            std_dev_values: std_map,
            confidence_intervals_95: ci_map,
            outliers: outliers_map,
            convergence: ConvergenceStatus {
                has_converged,
                replication_at_convergence,
                r_hat: r_hat_map,
            },
            recommendations,
        }
    }

    /// Calculate split R-hat (Gelman-Rubin / Stan Reference Manual diagnostic)
    fn calculate_r_hat(&self, values: &[f64]) -> f64 {
        if values.len() < 4 {
            return 1.0;
        }

        let max_abs = values.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        if !max_abs.is_finite() || max_abs == 0.0 {
            return 1.0;
        }
        let inv = 1.0 / max_abs;

        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Split into symmetric first and last halves (including final element on odd N)
        let mid = values.len() / 2;
        let chain1 = &values[..mid];
        let chain2 = &values[values.len() - mid..];
        let n = mid as f64;

        let mean1 = chain1.iter().map(|&v| v * inv).sum::<f64>() / n;
        let mean2 = chain2.iter().map(|&v| v * inv).sum::<f64>() / n;

        let var1 = chain1
            .iter()
            .map(|&v| (v * inv - mean1).powi(2))
            .sum::<f64>()
            / (n - 1.0).max(1.0);
        let var2 = chain2
            .iter()
            .map(|&v| (v * inv - mean2).powi(2))
            .sum::<f64>()
            / (n - 1.0).max(1.0);

        let var_within = (var1 + var2) / 2.0;
        let mean_overall = (mean1 + mean2) / 2.0;
        let var_between_mean = (mean1 - mean_overall).powi(2) + (mean2 - mean_overall).powi(2);
        let b = var_between_mean * n;

        // Gelman & Rubin (1992): var^+ = ((n - 1) / n) * W + (1 / n) * B
        let var_plus = ((n - 1.0) / n) * var_within + (1.0 / n) * b;

        let var_floor = f64::EPSILON * (mean_overall * mean_overall).max(f64::EPSILON);
        if var_within > var_floor {
            (var_plus / var_within).sqrt()
        } else if b > var_floor {
            1e6_f64
        } else {
            1.0
        }
    }

    /// Generate recommendations based on analysis
    fn generate_recommendations(
        &self,
        cv_map: &HashMap<String, f64>,
        r_hat_map: &HashMap<String, f64>,
        outliers: &HashMap<String, Vec<usize>>,
    ) -> Vec<String> {
        let threshold = self.config.stability_threshold.max(1e-4);
        let mut recommendations = Vec::new();

        let mut sorted_metrics: Vec<_> = cv_map.keys().cloned().collect();
        sorted_metrics.sort();

        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Check CV values against configured threshold
        for metric in &sorted_metrics {
            if let Some(&cv) = cv_map.get(metric) {
                if cv > 2.0 * threshold {
                    recommendations.push(format!(
                        "{}: High variability (CV={:.1}%). Consider more replications.",
                        metric,
                        cv * 100.0
                    ));
                } else if cv > threshold {
                    recommendations.push(format!(
                        "{}: Moderate variability (CV={:.1}%). Monitor this metric.",
                        metric,
                        cv * 100.0
                    ));
                }
            }
        }

        // Check convergence in deterministic metric order
        for metric in &sorted_metrics {
            if let Some(&r_hat) = r_hat_map.get(metric) {
                if r_hat > 1.05 {
                    recommendations.push(format!(
                        "{metric}: Not converged (R-hat={r_hat:.3}). More replications recommended."
                    ));
                }
            }
        }

        // Check outliers in deterministic metric order
        for metric in &sorted_metrics {
            if let Some(outlier_indices) = outliers.get(metric) {
                if !outlier_indices.is_empty() {
                    recommendations.push(format!(
                        "{}: {} outlier(s) detected. Review replication parameters.",
                        metric,
                        outlier_indices.len()
                    ));
                }
            }
        }

        if cv_map.is_empty() {
            recommendations.push(
                "Insufficient valid replications (N < 2). Additional replications required for stability."
                    .to_string(),
            );
        } else if recommendations.is_empty() {
            recommendations.push("Results show good reproducibility across seeds".to_string());
        }

        recommendations
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate detailed report
    #[must_use]
    pub fn generate_report(&self, result: &ReproducibilityResult) -> ReproducibilityReport {
        let mut metric_reports = HashMap::new();

        for (metric, &mean) in &result.mean_values {
            let std = result.std_dev_values.get(metric).copied().unwrap_or(0.0);
            let cv = result
                .coefficient_of_variation
                .get(metric)
                .copied()
                .unwrap_or(0.0);
            let (ci_lower, ci_upper) = result
                .confidence_intervals_95
                .get(metric)
                .copied()
                .unwrap_or((0.0, 0.0));

            metric_reports.insert(
                metric.clone(),
                MetricReport {
                    mean,
                    std_dev: std,
                    cv,
                    ci_lower,
                    ci_upper,
                    stability: StabilityLevel::from_cv(cv),
                },
            );
        }

        let (overall_cv, overall_stability) =
            if result.coefficient_of_variation.is_empty() || !result.is_stable {
                let cv_val = if result.coefficient_of_variation.is_empty() {
                    1.0
                } else {
                    result.coefficient_of_variation.values().sum::<f64>()
                        / result.coefficient_of_variation.len() as f64
                };
                (cv_val, StabilityLevel::Unstable)
            } else {
                let cv_val = result.coefficient_of_variation.values().sum::<f64>()
                    / result.coefficient_of_variation.len().max(1) as f64;
                (cv_val, StabilityLevel::from_cv(cv_val))
            };

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let summary = if result.is_stable {
            format!("Results are stable (avg CV={:.1}%)", overall_cv * 100.0)
        } else {
            format!(
                "Results show instability (avg CV={:.1}%). Additional replications recommended.",
                overall_cv * 100.0
            )
        };

        let convergence_assessment = if result.convergence.has_converged {
            format!(
                "Converged at {} replications",
                result.convergence.replication_at_convergence.unwrap_or(0)
            )
        } else {
            "Not converged. Consider increasing replications.".to_string()
        };

        ReproducibilityReport {
            summary,
            metrics_summary: metric_reports,
            overall_stability,
            convergence_assessment,
            recommendations: result.recommendations.clone(),
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Compare two result sets for statistical equivalence using Schuirmann's (1987)
    /// Two One-Sided Welch t-Tests (TOST, alpha=0.05 -> 90% Welch-Satterthwaite CI inside [-delta, +delta]).
    #[must_use]
    pub fn compare_for_equivalence(
        &self,
        results_a: &[ReplicationResult],
        results_b: &[ReplicationResult],
        metric: &str,
        threshold: f64,
    ) -> bool {
        let eff_threshold = if threshold.is_finite() && threshold > 0.0 {
            threshold
        } else if self.config.stability_threshold.is_finite()
            && self.config.stability_threshold > 0.0
        {
            self.config.stability_threshold
        } else {
            return false;
        };
        let values_a = collect_finite_metric_values(results_a, metric);
        let values_b = collect_finite_metric_values(results_b, metric);

        if values_a.len() < 2 || values_b.len() < 2 {
            return false;
        }

        let max_abs = values_a
            .iter()
            .chain(values_b.iter())
            .map(|v| v.abs())
            .fold(0.0_f64, f64::max);
        if !max_abs.is_finite() {
            return false;
        }
        if max_abs == 0.0 {
            return true;
        }
        let inv = 1.0 / max_abs;

        let n_a = values_a.len() as f64;
        let n_b = values_b.len() as f64;
        let mean_a = values_a.iter().map(|&v| v * inv).sum::<f64>() / n_a;
        let mean_b = values_b.iter().map(|&v| v * inv).sum::<f64>() / n_b;

        let var_a = values_a
            .iter()
            .map(|&v| (v * inv - mean_a).powi(2))
            .sum::<f64>()
            / (n_a - 1.0);
        let var_b = values_b
            .iter()
            .map(|&v| (v * inv - mean_b).powi(2))
            .sum::<f64>()
            / (n_b - 1.0);

        let scale = mean_a.abs().max(mean_b.abs()).max(f64::MIN_POSITIVE);
        let delta_abs = eff_threshold * scale;
        let diff = (mean_a - mean_b).abs();

        let se_sq = (var_a / n_a) + (var_b / n_b);
        if se_sq <= f64::EPSILON * scale * scale || se_sq <= f64::MIN_POSITIVE {
            return diff < delta_abs;
        }

        let se = se_sq.sqrt();
        let df = compute_welch_tost_df(var_a, n_a, var_b, n_b, se_sq);

        // Two-sided 90% Student-t critical value (alpha = 0.05 per one-sided TOST bound)
        let t_crit_90 = crate::validation::meta::dist::student_t_quantile(0.95, df.max(1.0));
        (diff + t_crit_90 * se) < delta_abs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_results(n: usize, seed_base: u64) -> Vec<ReplicationResult> {
        (0..n)
            .map(|i| {
                let noise = (i as f64 - n as f64 / 2.0) * 0.01;
                let mut metrics = HashMap::new();
                metrics.insert("fitness".to_string(), 0.85 + noise);
                metrics.insert("diversity".to_string(), 0.45 + noise * 0.5);

                // TAG: surface=simulation owner=research-team rule=SIM-001
                ReplicationResult {
                    index: i,
                    seed: seed_base + i as u64,
                    metrics,
                    execution_time_secs: 1.0,
                    success: true,
                    error: None,
                }
            })
            .collect()
    }

    #[test]
    fn test_stability_analyzer() {
        let config = ReproducibilityConfig::default();
        let analyzer = StabilityAnalyzer::new(config);
        let results = create_test_results(30, 42);

        let result = analyzer.analyze(&results);

        assert!(result.stability_score > 0.0);
        assert!(!result.mean_values.is_empty());
        assert!(!result.recommendations.is_empty());
    }

    #[test]
    fn test_equivalence_check() {
        let config = ReproducibilityConfig::default();
        let analyzer = StabilityAnalyzer::new(config);
        let results_a = create_test_results(30, 42);
        let results_b = create_test_results(30, 100);

        let is_equivalent =
            analyzer.compare_for_equivalence(&results_a, &results_b, "fitness", 0.05);
        assert!(is_equivalent); // Should be equivalent with small variations

        // Strict symmetry: compare_for_equivalence(A, B) == compare_for_equivalence(B, A)
        let is_equivalent_rev =
            analyzer.compare_for_equivalence(&results_b, &results_a, "fitness", 0.05);
        assert_eq!(is_equivalent, is_equivalent_rev);

        // Noisy small-sample N=2 series with close means must FAIL Welch TOST equivalence
        let mut m1 = HashMap::new();
        m1.insert("fitness".to_string(), 0.0);
        let mut m2 = HashMap::new();
        m2.insert("fitness".to_string(), 20.0);
        let noisy_a = vec![
            ReplicationResult {
                index: 0,
                seed: 1,
                metrics: m1,
                execution_time_secs: 1.0,
                success: true,
                error: None,
            },
            ReplicationResult {
                index: 1,
                seed: 2,
                metrics: m2,
                execution_time_secs: 1.0,
                success: true,
                error: None,
            },
        ];
        let mut m3 = HashMap::new();
        m3.insert("fitness".to_string(), 0.1);
        let mut m4 = HashMap::new();
        m4.insert("fitness".to_string(), 20.1);
        let noisy_b = vec![
            ReplicationResult {
                index: 0,
                seed: 3,
                metrics: m3,
                execution_time_secs: 1.0,
                success: true,
                error: None,
            },
            ReplicationResult {
                index: 1,
                seed: 4,
                metrics: m4,
                execution_time_secs: 1.0,
                success: true,
                error: None,
            },
        ];
        assert!(
            !analyzer.compare_for_equivalence(&noisy_a, &noisy_b, "fitness", 0.05),
            "High-variance N=2 series must NOT pass Welch TOST equivalence"
        );
    }

    #[test]
    fn test_empty_cohort_recommendations_not_vacuously_good() {
        let config = ReproducibilityConfig::default();
        let analyzer = StabilityAnalyzer::new(config);

        // Case 1: 0 replications
        let empty_results = Vec::<ReplicationResult>::new();
        let report_empty = analyzer.generate_report(&analyzer.analyze(&empty_results));
        assert!(report_empty
            .recommendations
            .iter()
            .any(|r| r.contains("No successful replications found")));
        assert!(!report_empty
            .recommendations
            .iter()
            .any(|r| r.contains("good reproducibility")));

        // Case 2: 1 replication (insufficient for variance estimation)
        let single_result = create_test_results(1, 42);
        let report_single = analyzer.generate_report(&analyzer.analyze(&single_result));
        assert!(report_single
            .recommendations
            .iter()
            .any(|r| r.contains("Insufficient valid replications")));
        assert!(!report_single
            .recommendations
            .iter()
            .any(|r| r.contains("good reproducibility")));
    }

    #[test]
    fn test_stability_preserves_outlier_indices_finite_rhat_and_continuous_score() {
        let config = ReproducibilityConfig::default();
        let analyzer = StabilityAnalyzer::new(config);

        // Failed replication index=1 + NaN at index=2 must preserve original ReplicationResult.index=7 for outlier
        let vals = [
            (0, true, Some(1.0)),
            (1, false, Some(1.0)),
            (2, true, Some(f64::NAN)),
            (3, true, Some(1.1)),
            (4, true, Some(1.2)),
            (5, true, Some(0.9)),
            (6, true, Some(1.05)),
            (7, true, Some(100.0)),
        ];
        let results: Vec<ReplicationResult> = vals
            .iter()
            .map(|&(idx, success, mv)| {
                let mut metrics = HashMap::new();
                if let Some(v) = mv {
                    metrics.insert("score".to_string(), v);
                }
                ReplicationResult {
                    index: idx,
                    seed: idx as u64,
                    metrics,
                    execution_time_secs: 1.0,
                    success,
                    error: None,
                }
            })
            .collect();
        let res = analyzer.analyze(&results);
        assert_eq!(res.outliers.get("score"), Some(&vec![7]));

        // Bimodal zero-within-variance halves: odd N=5 includes final element, finite R-hat, JSON serializable
        let bimodal: Vec<ReplicationResult> = [0.0, 0.0, 10.0, 10.0, 10.0]
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let mut metrics = HashMap::new();
                metrics.insert("score".to_string(), v);
                ReplicationResult {
                    index: i,
                    seed: i as u64,
                    metrics,
                    execution_time_secs: 1.0,
                    success: true,
                    error: None,
                }
            })
            .collect();
        let bi_res = analyzer.analyze(&bimodal);
        let rhat = bi_res.convergence.r_hat["score"];
        assert!(rhat.is_finite() && rhat > 1.05);
        assert!(!bi_res.convergence.has_converged);
        assert!(serde_json::to_string(&bi_res).is_ok());

        // Continuous stability_score across threshold
        let s_left = compute_continuous_stability_score(0.0999, 0.1, true);
        let s_right = compute_continuous_stability_score(0.1001, 0.1, true);
        assert!((s_left - s_right).abs() < 0.01);
    }

    #[test]
    fn test_student_t_ci_no_cliff_at_30_replications() {
        let analyzer = StabilityAnalyzer::new(ReproducibilityConfig::default());
        let results = create_test_results(31, 1); // df = 30
        let res = analyzer.analyze(&results);
        let mean = res.mean_values["fitness"];
        let std = res.std_dev_values["fitness"];
        let (lo, hi) = res.confidence_intervals_95["fitness"];
        let se = std / (31.0_f64).sqrt();
        let half_width = 0.5 * (hi - lo);
        let implied_t = (half_width / se).abs();
        let expected_t30 = 2.042_272;
        assert!(
            (implied_t - expected_t30).abs() < 1e-4 && (mean - 0.5 * (lo + hi)).abs() < 1e-12,
            "Expected continuous Student-t(df=30)={expected_t30}, got {implied_t}"
        );
    }

    #[test]
    fn test_stability_metrics_are_scale_equivariant_at_micro_scale() {
        let analyzer = StabilityAnalyzer::new(ReproducibilityConfig::default());
        let make = |scale: f64| -> (Vec<ReplicationResult>, Vec<ReplicationResult>) {
            let a = (0..10)
                .map(|i| {
                    let mut m = HashMap::new();
                    m.insert("x".to_string(), scale * (10.0 + (i as f64) * 0.1));
                    ReplicationResult {
                        index: i,
                        seed: i as u64,
                        metrics: m,
                        execution_time_secs: 1.0,
                        success: true,
                        error: None,
                    }
                })
                .collect();
            let b = (0..10)
                .map(|i| {
                    let mut m = HashMap::new();
                    m.insert("x".to_string(), scale * (10.05 + (i as f64) * 0.1));
                    ReplicationResult {
                        index: i,
                        seed: 100 + i as u64,
                        metrics: m,
                        execution_time_secs: 1.0,
                        success: true,
                        error: None,
                    }
                })
                .collect();
            (a, b)
        };
        let (a1, b1) = make(1.0);
        let (a_micro, b_micro) = make(1e-250);
        let (a_macro, b_macro) = make(1e250);
        let res1 = analyzer.analyze(&a1);
        let res_micro = analyzer.analyze(&a_micro);
        let res_macro = analyzer.analyze(&a_macro);
        assert!(
            (res1.coefficient_of_variation["x"] - res_micro.coefficient_of_variation["x"]).abs()
                < 1e-9
        );
        assert!(
            (res1.coefficient_of_variation["x"] - res_macro.coefficient_of_variation["x"]).abs()
                < 1e-9
        );
        assert!((res1.convergence.r_hat["x"] - res_micro.convergence.r_hat["x"]).abs() < 1e-9);
        assert!((res1.convergence.r_hat["x"] - res_macro.convergence.r_hat["x"]).abs() < 1e-9);
        assert_eq!(
            analyzer.compare_for_equivalence(&a1, &b1, "x", 0.05),
            analyzer.compare_for_equivalence(&a_micro, &b_micro, "x", 0.05)
        );
        assert_eq!(
            analyzer.compare_for_equivalence(&a1, &b1, "x", 0.05),
            analyzer.compare_for_equivalence(&a_macro, &b_macro, "x", 0.05)
        );
    }
}
