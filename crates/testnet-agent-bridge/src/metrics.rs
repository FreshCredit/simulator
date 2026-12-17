// TAG: surface=blockchain owner=blockchain-team rule=BC-001
//! Metrics collection and statistical analysis for `FreshCredit` testnet
//!
//! Provides:
//! - Mann-Whitney U test for comparing simulation groups
//! - Granger causality test for temporal relationships
//! - Block anchoring metrics tracking

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracing::{info, warn};

/// Metrics collected from agent simulations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationMetrics {
    pub simulation_id: String,
    pub agent_id: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub metrics: HashMap<String, f64>,
    pub fraud_score: Option<f64>,
    pub block_number: Option<u32>,
    pub extrinsic_hash: Option<String>,
}

/// Statistical test results
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatisticalTestResult {
    pub test_name: String,
    pub statistic: f64,
    pub p_value: f64,
    pub significant: bool,
    pub interpretation: String,
}

/// Mann-Whitney U test for comparing two independent samples
/// Used to compare fraud scores between control and treatment groups
// Allow: sample sizes and ranks are tiny compared to 2^52, so the usize→f64
// conversion is exact for every realistic input.
#[allow(clippy::cast_precision_loss)]
pub fn mann_whitney_u_test(sample_a: &[f64], sample_b: &[f64]) -> StatisticalTestResult {
    use statrs::distribution::{ContinuousCDF, Normal};
    #[allow(unused_imports)]
    use statrs::statistics::Statistics;

    let valid_a: Vec<f64> = sample_a.iter().copied().filter(|x| x.is_finite()).collect();
    let valid_b: Vec<f64> = sample_b.iter().copied().filter(|x| x.is_finite()).collect();

    let n1 = valid_a.len() as f64;
    let n2 = valid_b.len() as f64;

    if n1 < 2.0 || n2 < 2.0 {
        return StatisticalTestResult {
            test_name: "Mann-Whitney U".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            significant: false,
            // TAG: surface=blockchain owner=blockchain-team rule=BC-001
            interpretation: "Insufficient samples for test".to_string(),
        };
    }

    // Combine and rank samples with mid-rank assignment for ties
    let mut combined: Vec<(f64, usize)> = valid_a
        .iter()
        .map(|&x| (x, 0))
        .chain(valid_b.iter().map(|&x| (x, 1)))
        .collect();

    combined.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let n_total = combined.len();
    let mut sum_ranks_a = 0.0f64;
    let mut sum_ranks_b = 0.0f64;
    let mut tie_sum = 0.0f64;

    let mut i = 0;
    while i < n_total {
        let mut j = i + 1;
        while j < n_total && combined[j].0 == combined[i].0 {
            j += 1;
        }
        let tie_count = (j - i) as f64;
        let mid_rank = (i + 1 + j) as f64 / 2.0;

        if tie_count > 1.0 {
            tie_sum += tie_count.powi(3) - tie_count;
        }

        for item in &combined[i..j] {
            if item.1 == 0 {
                sum_ranks_a += mid_rank;
            } else {
                sum_ranks_b += mid_rank;
            }
        }
        i = j;
    }

    // Calculate U statistics
    let u1 = sum_ranks_a - (n1 * (n1 + 1.0)) / 2.0;
    let u2 = sum_ranks_b - (n2 * (n2 + 1.0)) / 2.0;
    let u = u1.min(u2);

    // Normal approximation with Lehmann/Mann-Whitney tie & continuity correction
    let mean_u = (n1 * n2) / 2.0;
    let n = n1 + n2;
    let tie_correction = if n > 1.0 {
        tie_sum / (n * (n - 1.0))
    } else {
        0.0
    };
    let var_u = ((n1 * n2) / 12.0) * (n + 1.0 - tie_correction);

    let p_value = if !var_u.is_finite() || var_u <= f64::MIN_POSITIVE {
        1.0
    } else {
        let std_u = var_u.sqrt();
        let diff = (u - mean_u).abs();
        let z = if diff > 0.5 {
            (diff - 0.5) / std_u
        } else {
            0.0
        };
        if let Ok(normal) = Normal::new(0.0, 1.0) {
            (2.0 * (1.0 - normal.cdf(z))).clamp(0.0, 1.0)
        } else {
            1.0
        }
    };

    let significant = p_value < 0.05;
    let interpretation = if significant {
        format!(
            "Significant difference detected (p={p_value:.4}). Groups likely have different distributions.",
        )
    } else {
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        format!(
            "No significant difference (p={p_value:.4}). Groups likely have similar distributions.",
        )
    };

    StatisticalTestResult {
        test_name: "Mann-Whitney U".to_string(),
        statistic: u,
        p_value,
        significant,
        interpretation,
    }
}

fn apply_householder_col(mat: &mut [Vec<f64>], rhs: &mut [f64], j: usize, row: usize) -> bool {
    let n = rhs.len();
    let col_norm: f64 = mat[j].iter().map(|v| v * v).sum::<f64>().sqrt();
    if !col_norm.is_finite() || col_norm == 0.0 {
        return false;
    }
    let tail_sq: f64 = mat[j][row..].iter().map(|v| v * v).sum();
    let norm = tail_sq.sqrt();
    if !norm.is_finite() || norm <= col_norm * f64::EPSILON * 64.0 {
        return false;
    }
    let x0 = mat[j][row];
    let alpha = if x0 >= 0.0 { -norm } else { norm };
    let v0 = x0 - alpha;
    let v_sq = v0 * v0 + (tail_sq - x0 * x0);
    if v_sq <= f64::MIN_POSITIVE {
        return false;
    }
    mat[j][row] = v0;
    let inv_beta = 2.0 / v_sq;
    let (left, right) = mat.split_at_mut(j + 1);
    let pivot_col = &left[j];
    for mat_k in right {
        let dot: f64 = (row..n).map(|r| pivot_col[r] * mat_k[r]).sum();
        let scale = inv_beta * dot;
        for r in row..n {
            mat_k[r] -= scale * pivot_col[r];
        }
    }
    let dot_y: f64 = (row..n).map(|r| pivot_col[r] * rhs[r]).sum();
    let scale_y = inv_beta * dot_y;
    for r in row..n {
        rhs[r] -= scale_y * pivot_col[r];
    }
    true
}

/// Householder QR residual sum of squares for OLS regression `y ~ cols`,
/// equilibrating each column by its L_inf norm (preserving span(X D) == span(X))
/// and scaling `rhs` by its L_inf norm so extreme magnitudes (e.g., 1e-180 or 1e+180)
/// never underflow/overflow `tail_sq` or `rss`.
fn ols_qr_rss(cols: &[Vec<f64>], y: &[f64]) -> Option<(f64, usize)> {
    let n = y.len();
    let p = cols.len();
    if n <= p || cols.iter().any(|c| c.len() != n) {
        return None;
    }
    let mut mat: Vec<Vec<f64>> = cols
        .iter()
        .map(|col| {
            let scale = col.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            if scale.is_finite() && scale > 0.0 {
                col.iter().map(|v| v / scale).collect()
            } else {
                vec![0.0; n]
            }
        })
        .collect();
    let y_scale = y.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    if !y_scale.is_finite() || y_scale == 0.0 {
        return Some((0.0, 0));
    }
    let mut rhs: Vec<f64> = y.iter().map(|v| v / y_scale).collect();
    let mut row = 0usize;

    for j in 0..p {
        if apply_householder_col(&mut mat, &mut rhs, j, row) {
            row += 1;
            if row >= n {
                break;
            }
        }
    }
    let rss_scaled: f64 = rhs[row..].iter().map(|v| v * v).sum();
    Some((rss_scaled * y_scale * y_scale, row))
}

/// Granger causality F-test comparing restricted AR(p) vs unrestricted ADL(p,p)
/// on the common post-lag sample `t in [max_lag, n)`, evaluated against the exact
/// `FisherSnedecor(p, T - 2p - 1)` CDF.
#[allow(dead_code, clippy::cast_precision_loss)]
pub fn granger_causality_test(x: &[f64], y: &[f64], max_lag: usize) -> StatisticalTestResult {
    use statrs::distribution::{ContinuousCDF, FisherSnedecor};

    if x.len() != y.len()
        || max_lag == 0
        || x.len() <= 3 * max_lag + 1
        || x.iter().any(|v| !v.is_finite())
        || y.iter().any(|v| !v.is_finite())
    {
        return StatisticalTestResult {
            test_name: "Granger Causality".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            significant: false,
            interpretation: "Insufficient or non-finite data for test".to_string(),
        };
    }

    let n = x.len();
    let t_obs = n - max_lag;
    let y_target: Vec<f64> = y[max_lag..].to_vec();
    let mean_y = y_target.iter().sum::<f64>() / t_obs as f64;
    let y_dev_max = y_target
        .iter()
        .map(|v| (v - mean_y).abs())
        .fold(0.0_f64, f64::max);
    let y_abs_max = y_target.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    if !y_dev_max.is_finite() || y_dev_max <= 0.0 || y_dev_max <= y_abs_max * f64::EPSILON * 16.0 {
        return StatisticalTestResult {
            test_name: "Granger Causality".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            significant: false,
            interpretation: "Target series is constant".to_string(),
        };
    }

    let y_norm: Vec<f64> = y_target.iter().map(|v| (v - mean_y) / y_dev_max).collect();
    let tss_y_norm: f64 = y_norm.iter().map(|v| v * v).sum();

    let mut cols_r: Vec<Vec<f64>> = Vec::with_capacity(1 + max_lag);
    cols_r.push(vec![1.0; t_obs]);
    for lag in 1..=max_lag {
        cols_r.push((max_lag..n).map(|t| y[t - lag]).collect());
    }
    let mut cols_u = cols_r.clone();
    for lag in 1..=max_lag {
        cols_u.push((max_lag..n).map(|t| x[t - lag]).collect());
    }

    let (Some((rss_r, _)), Some((rss_u, rank_u))) =
        (ols_qr_rss(&cols_r, &y_norm), ols_qr_rss(&cols_u, &y_norm))
    else {
        return StatisticalTestResult {
            test_name: "Granger Causality".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            significant: false,
            interpretation: "Underdetermined regression model".to_string(),
        };
    };

    let df1 = max_lag as f64;
    let df2 = t_obs.saturating_sub(rank_u.max(2 * max_lag + 1)) as f64;
    let rss_floor = tss_y_norm * f64::EPSILON * 64.0;
    let (f_statistic, p_value) = if df2 < 1.0 || rss_r <= rss_u + rss_floor * 0.25 {
        (0.0, 1.0)
    } else if rss_u <= rss_floor {
        (f64::INFINITY, 0.0)
    } else {
        let f = (((rss_r - rss_u) / df1) / (rss_u / df2)).max(0.0);
        let p =
            FisherSnedecor::new(df1, df2).map_or(1.0, |dist| (1.0 - dist.cdf(f)).clamp(0.0, 1.0));
        (f, p)
    };

    let significant = p_value < 0.05;
    let interpretation = if significant {
        format!("X Granger-causes Y over {max_lag} lag(s) (F={f_statistic:.2}, p={p_value:.4}).")
    } else {
        format!("No Granger causality detected over {max_lag} lag(s) (F={f_statistic:.2}, p={p_value:.4}).")
    };

    StatisticalTestResult {
        test_name: "Granger Causality".to_string(),
        statistic: f_statistic,
        p_value,
        significant,
        interpretation,
    }
}

/// Calculate Pearson correlation coefficient
// Allow: sample lengths are tiny compared to 2^52, so the usize→f64
// conversion is exact for every realistic input.
#[allow(dead_code, clippy::cast_precision_loss)]
fn calculate_correlation(x: &[f64], y: &[f64]) -> f64 {
    if x.len() != y.len() || x.is_empty() {
        return 0.0;
    }

    let pairs: Vec<(f64, f64)> = x
        .iter()
        .zip(y.iter())
        .filter(|(&a, &b)| a.is_finite() && b.is_finite())
        .map(|(&a, &b)| (a, b))
        .collect();

    if pairs.len() < 2 {
        return 0.0;
    }

    let n = pairs.len() as f64;
    let mean_x: f64 = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y: f64 = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let sx = pairs
        .iter()
        .map(|p| (p.0 - mean_x).abs())
        .fold(0.0_f64, f64::max);
    let sy = pairs
        .iter()
        .map(|p| (p.1 - mean_y).abs())
        .fold(0.0_f64, f64::max);
    let max_x = pairs.iter().map(|p| p.0.abs()).fold(0.0_f64, f64::max);
    let max_y = pairs.iter().map(|p| p.1.abs()).fold(0.0_f64, f64::max);
    if !sx.is_finite()
        || !sy.is_finite()
        || sx == 0.0
        || sy == 0.0
        || sx <= max_x * f64::EPSILON * 16.0
        || sy <= max_y * f64::EPSILON * 16.0
    {
        return 0.0;
    }

    // TAG: surface=blockchain owner=blockchain-team rule=BC-001
    let mut numerator = 0.0;
    let mut denom_x = 0.0;
    let mut denom_y = 0.0;

    for &(xi, yi) in &pairs {
        let dx = (xi - mean_x) / sx;
        let dy = (yi - mean_y) / sy;
        numerator += dx * dy;
        denom_x += dx * dx;
        denom_y += dy * dy;
    }

    let denom = (denom_x * denom_y).sqrt();
    if !denom.is_finite() || denom <= f64::MIN_POSITIVE {
        0.0
    } else {
        (numerator / denom).clamp(-1.0, 1.0)
    }
}

/// Metrics collector for batching and analysis
pub struct MetricsCollector {
    pub metrics: Vec<SimulationMetrics>,
    max_size: usize,
}

impl MetricsCollector {
    pub fn new(max_size: usize) -> Self {
        Self {
            metrics: Vec::with_capacity(max_size),
            max_size,
        }
    }

    pub fn add(&mut self, metric: SimulationMetrics) {
        if self.max_size == 0 {
            return;
        }
        if self.metrics.len() >= self.max_size {
            self.metrics.remove(0);
        }
        self.metrics.push(metric);
    }

    pub fn get_fraud_scores_by_agent(&self, agent_id: &str) -> Vec<f64> {
        self.metrics
            .iter()
            .filter(|m| m.agent_id == agent_id)
            .filter_map(|m| m.fraud_score)
            .collect()
    }

    #[allow(dead_code)]
    // TAG: surface=blockchain owner=blockchain-team rule=BC-001
    pub fn get_time_series(&self, metric_name: &str) -> Vec<(chrono::DateTime<chrono::Utc>, f64)> {
        self.metrics
            .iter()
            .filter_map(|m| m.metrics.get(metric_name).map(|&v| (m.timestamp, v)))
            .collect()
    }

    pub fn compare_agents(&self, agent_a: &str, agent_b: &str) -> Option<StatisticalTestResult> {
        let scores_a = self.get_fraud_scores_by_agent(agent_a);
        let scores_b = self.get_fraud_scores_by_agent(agent_b);

        if scores_a.len() < 5 || scores_b.len() < 5 {
            warn!("Insufficient data for comparison");
            return None;
        }

        info!(
            "Comparing agents: {} (n={}) vs {} (n={})",
            agent_a,
            scores_a.len(),
            agent_b,
            scores_b.len()
        );

        Some(mann_whitney_u_test(&scores_a, &scores_b))
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.metrics.clear();
    }

    pub fn len(&self) -> usize {
        self.metrics.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.metrics.is_empty()
    }
}

#[cfg(test)]
// Allow: tests assert exact sentinel values (0.0 correlations, 1.0
// p-values for insufficient-data paths) where approximate comparison
// would weaken the assertion.
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn test_mann_whitney_u() {
        // Control group (lower fraud scores)
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        let control = vec![0.1, 0.15, 0.12, 0.18, 0.11, 0.14, 0.13, 0.16];

        // Treatment group (higher fraud scores)
        let treatment = vec![0.45, 0.52, 0.48, 0.55, 0.50, 0.47, 0.53, 0.49];

        let result = mann_whitney_u_test(&control, &treatment);

        assert!(
            result.p_value < 0.05,
            "Should detect significant difference"
        );
        assert!(result.significant);
    }

    #[test]
    fn test_correlation() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 6.0, 8.0, 10.0];

        let corr = calculate_correlation(&x, &y);
        assert!((corr - 1.0).abs() < 0.001, "Perfect correlation expected");
    }

    #[test]
    fn test_metrics_collector() {
        let mut collector = MetricsCollector::new(100);

        // Add some metrics
        for i in 0..10 {
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-{i}"),
                agent_id: "agent-1".to_string(),
                timestamp: chrono::Utc::now(),
                metrics: HashMap::new(),
                fraud_score: Some(f64::from(i) * 0.1),
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }

        assert_eq!(collector.len(), 10);

        let scores = collector.get_fraud_scores_by_agent("agent-1");
        assert_eq!(scores.len(), 10);
    }

    #[test]
    fn test_mann_whitney_u_insufficient_samples() {
        let a = vec![0.5];
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        let b = vec![0.6];
        let result = mann_whitney_u_test(&a, &b);
        assert!(!result.significant);
        assert_eq!(result.p_value, 1.0);
        assert!(result.interpretation.contains("Insufficient"));
    }

    #[test]
    fn test_mann_whitney_u_no_significant_difference() {
        // Same distribution samples
        let sample_a = vec![0.3, 0.31, 0.29, 0.32, 0.30, 0.28, 0.33, 0.31];
        let sample_b = vec![0.30, 0.32, 0.28, 0.31, 0.29, 0.33, 0.30, 0.31];
        let result = mann_whitney_u_test(&sample_a, &sample_b);
        assert!(
            !result.significant,
            "Should not detect significant difference for same distribution"
        );
        assert!(result.p_value >= 0.05);
    }

    #[test]
    fn test_correlation_empty() {
        let corr = calculate_correlation(&[], &[]);
        assert_eq!(corr, 0.0);
    }

    #[test]
    fn test_correlation_mismatched_lengths() {
        let x = vec![1.0, 2.0];
        let y = vec![1.0];
        let corr = calculate_correlation(&x, &y);
        assert_eq!(corr, 0.0);
    }

    #[test]
    fn test_correlation_perfect_negative() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![5.0, 4.0, 3.0, 2.0, 1.0];
        let corr = calculate_correlation(&x, &y);
        assert!(
            (corr - (-1.0)).abs() < 0.001,
            "Perfect negative correlation expected, got {corr}"
        );
    }

    #[test]
    fn test_correlation_zero_variance() {
        let x = vec![1.0, 1.0, 1.0];
        let y = vec![1.0, 2.0, 3.0];
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        let corr = calculate_correlation(&x, &y);
        assert_eq!(corr, 0.0);
    }

    #[test]
    fn test_metrics_collector_max_size_eviction() {
        let mut collector = MetricsCollector::new(5);
        for i in 0..10 {
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-{i}"),
                agent_id: "agent-1".to_string(),
                timestamp: chrono::Utc::now(),
                metrics: HashMap::new(),
                fraud_score: Some(f64::from(i)),
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }
        assert_eq!(collector.len(), 5);
        // Oldest entries should have been evicted, so fraud scores should be [5,6,7,8,9]
        let scores = collector.get_fraud_scores_by_agent("agent-1");
        assert_eq!(scores, vec![5.0, 6.0, 7.0, 8.0, 9.0]);
    }

    #[test]
    fn test_metrics_collector_get_fraud_scores_filters_by_agent() {
        let mut collector = MetricsCollector::new(100);
        for i in 0..5 {
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-{i}"),
                agent_id: "agent-1".to_string(),
                timestamp: chrono::Utc::now(),
                metrics: HashMap::new(),
                fraud_score: Some(f64::from(i)),
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }
        for i in 0..3 {
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-b-{i}"),
                agent_id: "agent-2".to_string(),
                timestamp: chrono::Utc::now(),
                metrics: HashMap::new(),
                fraud_score: Some(f64::from(i + 10)),
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        let scores_1 = collector.get_fraud_scores_by_agent("agent-1");
        assert_eq!(scores_1.len(), 5);
        assert_eq!(scores_1, vec![0.0, 1.0, 2.0, 3.0, 4.0]);

        let scores_2 = collector.get_fraud_scores_by_agent("agent-2");
        assert_eq!(scores_2.len(), 3);
        assert_eq!(scores_2, vec![10.0, 11.0, 12.0]);

        let scores_3 = collector.get_fraud_scores_by_agent("nonexistent");
        assert!(scores_3.is_empty());
    }

    #[test]
    fn test_metrics_collector_compare_agents_insufficient_data() {
        let mut collector = MetricsCollector::new(100);
        for i in 0..3 {
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-{i}"),
                agent_id: "agent-a".to_string(),
                timestamp: chrono::Utc::now(),
                metrics: HashMap::new(),
                fraud_score: Some(f64::from(i)),
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }
        for i in 0..3 {
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-{i}"),
                agent_id: "agent-b".to_string(),
                timestamp: chrono::Utc::now(),
                metrics: HashMap::new(),
                fraud_score: Some(f64::from(i)),
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }
        let result = collector.compare_agents("agent-a", "agent-b");
        assert!(result.is_none());
    }

    #[test]
    fn test_metrics_collector_get_time_series() {
        let mut collector = MetricsCollector::new(100);
        let now = chrono::Utc::now();
        for i in 0..3 {
            let mut metrics = HashMap::new();
            metrics.insert("trust_score".to_string(), f64::from(i * 10));
            metrics.insert("other_metric".to_string(), 99.0);
            // TAG: surface=blockchain owner=blockchain-team rule=BC-001
            collector.add(SimulationMetrics {
                simulation_id: format!("sim-{i}"),
                agent_id: "agent-1".to_string(),
                timestamp: now + chrono::Duration::seconds(i64::from(i)),
                metrics,
                fraud_score: None,
                block_number: Some(u32::try_from(i).unwrap_or(0)),
                extrinsic_hash: None,
            });
        }
        let series = collector.get_time_series("trust_score");
        assert_eq!(series.len(), 3);
        assert_eq!(
            series.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
            vec![0.0, 10.0, 20.0]
        );

        let empty_series = collector.get_time_series("nonexistent");
        assert!(empty_series.is_empty());
    }

    #[test]
    fn test_metrics_collector_clear() {
        let mut collector = MetricsCollector::new(100);
        collector.add(SimulationMetrics {
            simulation_id: "sim-1".to_string(),
            agent_id: "agent-1".to_string(),
            timestamp: chrono::Utc::now(),
            metrics: HashMap::new(),
            fraud_score: Some(0.5),
            block_number: Some(1),
            extrinsic_hash: None,
        });
        assert_eq!(collector.len(), 1);
        assert!(!collector.is_empty());
        collector.clear();
        assert_eq!(collector.len(), 0);
        assert!(collector.is_empty());
    }

    #[test]
    fn test_granger_causality_insufficient_data() {
        let x = vec![1.0, 2.0];
        let y = vec![1.0, 2.0];
        let result = granger_causality_test(&x, &y, 2);
        assert!(!result.significant);
        assert_eq!(result.p_value, 1.0);
        assert!(result.interpretation.contains("Insufficient"));
    }

    #[test]
    fn test_mann_whitney_identical_tied_samples_not_significant() {
        let sample_a = vec![1.0; 10];
        let sample_b = vec![1.0; 10];
        let res = mann_whitney_u_test(&sample_a, &sample_b);
        assert!(!res.significant);
        assert_eq!(res.p_value, 1.0);
        assert_eq!(res.statistic, 50.0);
    }

    #[test]
    fn test_granger_causality_small_sample_df_guard() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 6.0, 8.0, 10.0];
        // max_lag = 3 with n = 5: n <= 2*3 + 1 (5 <= 7), must return insufficient data rather than negative F-statistic
        let res = granger_causality_test(&x, &y, 3);
        assert!(!res.significant);
        assert_eq!(res.p_value, 1.0);
        assert_eq!(res.statistic, 0.0);
    }

    #[test]
    fn test_granger_ols_detects_causal_flow_and_rejects_independent_ar1_and_constant() {
        // Deterministic LCG innovations (no rand dev-dep needed)
        let mut s = 123456789u64;
        let mut next_u = || -> f64 {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (((s >> 33) as f64) / ((1u64 << 31) as f64)) - 0.5
        };

        let n = 120usize;
        let mut x = vec![0.0; n];
        let mut y_causal = vec![0.0; n];
        let mut y_indep = vec![0.0; n];
        for t in 1..n {
            let ex = next_u();
            let ey1 = next_u() * 0.05;
            let ey2 = next_u();
            x[t] = 0.7 * x[t - 1] + ex;
            y_causal[t] = 0.5 * y_causal[t - 1] + 0.9 * x[t - 1] + ey1;
            y_indep[t] = 0.85 * y_indep[t - 1] + ey2;
        }

        let causal = granger_causality_test(&x, &y_causal, 2);
        assert!(
            causal.significant,
            "Causal flow must be detected: {causal:?}"
        );
        assert!(causal.p_value < 1e-4);

        let indep = granger_causality_test(&x, &y_indep, 2);
        assert!(
            !indep.significant,
            "Independent AR(1) must not trigger false Granger causality: {indep:?}"
        );

        let const_x = vec![2.5; n];
        let const_res = granger_causality_test(&const_x, &y_causal, 2);
        assert!(!const_res.significant);
        assert_eq!(const_res.p_value, 1.0);
    }

    #[test]
    fn test_micro_scale_mann_whitney_and_correlation_and_exact_ties() {
        let a = vec![1e-180, 2e-180, 3e-180, 4e-180, 5e-180];
        let b = vec![6e-180, 7e-180, 8e-180, 9e-180, 10e-180];
        let mw = mann_whitney_u_test(&a, &b);
        assert!(
            mw.significant,
            "Micro-scale distinct samples must remain significant"
        );
        assert!((calculate_correlation(&a, &b) - 1.0).abs() < 1e-12);

        let mut s = 987654321u64;
        let mut next_u = || -> f64 {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (((s >> 33) as f64) / ((1u64 << 31) as f64)) - 0.5
        };
        let n = 80usize;
        let mut x_micro = vec![0.0; n];
        let mut y_macro = vec![0.0; n];
        for t in 1..n {
            x_micro[t] = (0.7 * (x_micro[t - 1] / 1e-170) + next_u()) * 1e-170;
            y_macro[t] = (0.5 * (y_macro[t - 1] / 1e170)
                + 0.9 * (x_micro[t - 1] / 1e-170)
                + next_u() * 0.05)
                * 1e170;
        }
        let g = granger_causality_test(&x_micro, &y_macro, 2);
        assert!(
            g.significant,
            "Equilibrated QR Granger must handle 1e-170 vs 1e+170: {g:?}"
        );
    }
    // TAG: surface=blockchain owner=blockchain-team rule=BC-001
}
