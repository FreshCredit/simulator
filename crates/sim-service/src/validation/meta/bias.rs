// TAG: surface=simulation owner=research-team rule=SIM-001
//! Publication bias tests and diagnostics (Egger, Begg, Trim-and-fill)

use super::dist::{normal_cdf, student_t_cdf};
use super::heterogeneity::estimate_tau_squared;
use super::types::*;

/// Test for publication bias
#[must_use]
pub fn test_publication_bias(
    config: &MetaAnalysisConfig,
    studies: &[Study],
) -> Vec<BiasTestResult> {
    let mut results = Vec::new();

    match config.bias_test {
        PublicationBiasTest::Egger => {
            results.push(egger_test(studies));
        }
        PublicationBiasTest::Begg => {
            results.push(begg_test(studies));
        }
        PublicationBiasTest::TrimAndFill => {
            results.push(trim_and_fill(config, studies));
        }
        PublicationBiasTest::None => {}
    }

    results
}

/// Filter studies to only valid entries with finite effect size and positive standard error
fn filter_valid_studies(studies: &[Study]) -> Vec<Study> {
    studies
        .iter()
        .filter(|s| {
            s.effect_size.is_finite() && s.standard_error.is_finite() && s.standard_error > 0.0
        })
        .cloned()
        .collect()
}

fn median_positive_se(studies: &[Study]) -> f64 {
    let mut ses: Vec<f64> = studies
        .iter()
        .map(|s| s.standard_error)
        .filter(|se| se.is_finite() && *se > 0.0)
        .collect();
    if ses.is_empty() {
        return 1.0;
    }
    ses.sort_by(f64::total_cmp);
    ses[ses.len() / 2]
}

/// Egger's regression test
#[must_use]
pub fn egger_test(studies: &[Study]) -> BiasTestResult {
    let valid_studies = filter_valid_studies(studies);
    let n = valid_studies.len() as f64;
    if valid_studies.len() < 3 {
        return BiasTestResult {
            test: "Egger's regression test".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            interpretation: "Insufficient studies for regression test (k < 3)".to_string(),
            adjusted_estimate: None,
        };
    }

    let se_scale = median_positive_se(&valid_studies);
    let y: Vec<f64> = valid_studies
        .iter()
        .map(|s| s.effect_size / s.standard_error)
        .collect();
    let x: Vec<f64> = valid_studies
        .iter()
        .map(|s| se_scale / s.standard_error)
        .collect();

    let mean_x = x.iter().sum::<f64>() / n;
    let mean_y = y.iter().sum::<f64>() / n;

    let ss_xy: f64 = x
        .iter()
        .zip(y.iter())
        .map(|(xi, yi)| (xi - mean_x) * (yi - mean_y))
        .sum();
    let ss_xx: f64 = x.iter().map(|xi| (xi - mean_x).powi(2)).sum();
    let xx_floor = (mean_x * f64::EPSILON * 64.0)
        .powi(2)
        .max(f64::MIN_POSITIVE);

    if !ss_xx.is_finite() || ss_xx <= xx_floor {
        return BiasTestResult {
            test: "Egger's regression test".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            interpretation: "Insufficient variance in precision for regression test".to_string(),
            adjusted_estimate: None,
        };
    }

    let slope = ss_xy / ss_xx;
    let intercept = mean_y - slope * mean_x;

    let mut ss_resid = 0.0;
    for i in 0..valid_studies.len() {
        let pred = intercept + slope * x[i];
        ss_resid += (y[i] - pred).powi(2);
    }
    let mse = ss_resid / (n - 2.0).max(1.0);
    let se_intercept = (mse * (1.0 / n + mean_x.powi(2) / ss_xx)).sqrt();

    let t_stat = if se_intercept > 0.0 {
        intercept / se_intercept
    } else {
        0.0
    };

    let df = (n - 2.0).max(1.0);
    let p_value = 2.0 * (1.0 - student_t_cdf(t_stat.abs(), df));

    let interpretation = if p_value < 0.05 {
        "Significant asymmetry detected (potential publication bias)".to_string()
    } else {
        "No significant asymmetry detected".to_string()
    };

    BiasTestResult {
        test: "Egger's regression test".to_string(),
        statistic: t_stat,
        p_value,
        interpretation,
        adjusted_estimate: None,
    }
}

/// Begg & Mazumdar (1994) rank correlation test for publication bias
#[must_use]
pub fn begg_test(studies: &[Study]) -> BiasTestResult {
    let valid_studies = filter_valid_studies(studies);
    let n = valid_studies.len();
    if n < 3 {
        return BiasTestResult {
            test: "Begg's rank correlation test".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            interpretation: "Insufficient studies for rank correlation".to_string(),
            adjusted_estimate: None,
        };
    }

    let se_scale = median_positive_se(&valid_studies);
    let norm_studies: Vec<Study> = valid_studies
        .iter()
        .map(|s| Study {
            effect_size: s.effect_size / se_scale,
            standard_error: s.standard_error / se_scale,
            ..s.clone()
        })
        .collect();

    let inv_vars: Vec<f64> = norm_studies
        .iter()
        .map(|s| {
            1.0 / (s.standard_error * s.standard_error)
                .max(super::heterogeneity::RELATIVE_VARIANCE_FLOOR)
        })
        .collect();
    let sum_inv_v: f64 = inv_vars.iter().sum();
    let pooled_mean = if sum_inv_v > 0.0 && sum_inv_v.is_finite() {
        norm_studies
            .iter()
            .zip(&inv_vars)
            .map(|(s, &w)| s.effect_size * w)
            .sum::<f64>()
            / sum_inv_v
    } else {
        0.0
    };
    let inv_sum = if sum_inv_v > 0.0 && sum_inv_v.is_finite() {
        1.0 / sum_inv_v
    } else {
        0.0
    };
    let std_effects: Vec<f64> = norm_studies
        .iter()
        .map(|s| {
            let v_i = (s.standard_error * s.standard_error)
                .max(super::heterogeneity::RELATIVE_VARIANCE_FLOOR);
            let v_star = (v_i - inv_sum).max(v_i * 1e-12);
            (s.effect_size - pooled_mean) / v_star.sqrt()
        })
        .collect();

    let se_vec: Vec<f64> = norm_studies.iter().map(|s| s.standard_error).collect();
    let Some((tau, p_value)) = kendall_tau_b_with_ties(&se_vec, &std_effects) else {
        return BiasTestResult {
            test: "Begg's rank correlation test".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            interpretation:
                "Insufficient variance in effect sizes or precision for rank correlation"
                    .to_string(),
            adjusted_estimate: None,
        };
    };

    let interpretation = if p_value < 0.05 {
        "Significant rank correlation detected (potential publication bias)".to_string()
    } else {
        "No significant rank correlation detected".to_string()
    };

    BiasTestResult {
        test: "Begg's rank correlation test".to_string(),
        statistic: tau,
        p_value,
        interpretation,
        adjusted_estimate: None,
    }
}

fn tie_group_variance_terms(values: &[f64]) -> (f64, f64, f64, i64) {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut vt = 0.0_f64;
    let mut t1 = 0.0_f64;
    let mut t2 = 0.0_f64;
    let mut tie_pairs = 0_i64;
    let mut i = 0;
    while i < sorted.len() {
        let mut j = i + 1;
        while j < sorted.len() && sorted[j].total_cmp(&sorted[i]) == std::cmp::Ordering::Equal {
            j += 1;
        }
        let g = (j - i) as i64;
        if g > 1 {
            let gf = g as f64;
            tie_pairs += g * (g - 1) / 2;
            vt += gf * (gf - 1.0) * (2.0 * gf + 5.0);
            t1 += gf * (gf - 1.0);
            t2 += gf * (gf - 1.0) * (gf - 2.0);
        }
        i = j;
    }
    (vt, t1, t2, tie_pairs)
}

/// Kendall's tau-b with exact Kendall (1970) tie-adjusted score variance `Var(S)`.
fn kendall_tau_b_with_ties(x: &[f64], y: &[f64]) -> Option<(f64, f64)> {
    use std::cmp::Ordering;
    let n = x.len().min(y.len());
    if n < 2 {
        return None;
    }
    let mut concordant = 0_i64;
    let mut discordant = 0_i64;
    for i in 0..n {
        for j in (i + 1)..n {
            let ord_x = x[i].total_cmp(&x[j]);
            let ord_y = y[i].total_cmp(&y[j]);
            match (ord_x, ord_y) {
                (Ordering::Equal, _) | (_, Ordering::Equal) => {}
                (Ordering::Greater, Ordering::Greater) | (Ordering::Less, Ordering::Less) => {
                    concordant += 1;
                }
                (Ordering::Greater, Ordering::Less) | (Ordering::Less, Ordering::Greater) => {
                    discordant += 1;
                }
            }
        }
    }
    let (vt, xt1, xt2, ties_x) = tie_group_variance_terms(&x[..n]);
    let (vu, yt1, yt2, ties_y) = tie_group_variance_terms(&y[..n]);
    let nf = n as f64;
    let total_pairs = nf * (nf - 1.0) / 2.0;
    let denom = ((total_pairs - ties_x as f64) * (total_pairs - ties_y as f64)).sqrt();
    if !denom.is_finite() || denom <= 0.0 {
        return None;
    }
    let s = (concordant - discordant) as f64;
    let tau = s / denom;
    let v0 = nf * (nf - 1.0) * (2.0 * nf + 5.0);
    let v1 = (xt1 * yt1) / (2.0 * nf * (nf - 1.0));
    let v2 = if n > 2 {
        (xt2 * yt2) / (9.0 * nf * (nf - 1.0) * (nf - 2.0))
    } else {
        0.0
    };
    let var_s = (v0 - vt - vu) / 18.0 + v1 + v2;
    let p_value = if var_s > 0.0 {
        let z = s.abs() / var_s.sqrt();
        (2.0 * (1.0 - normal_cdf(z))).clamp(0.0, 1.0)
    } else {
        1.0
    };
    Some((tau, p_value))
}

fn count_wilcoxon_signed_rank_sums(dev_pairs: &[(usize, f64, f64)]) -> (f64, f64) {
    let mut rank_sum_pos = 0.0;
    let mut rank_sum_neg = 0.0;
    let mut i = 0;
    while i < dev_pairs.len() {
        let mut j = i + 1;
        while j < dev_pairs.len()
            && dev_pairs[j].2.total_cmp(&dev_pairs[i].2) == std::cmp::Ordering::Equal
        {
            j += 1;
        }
        let avg_rank = (i + 1 + j) as f64 / 2.0;
        for k_idx in i..j {
            let dev = dev_pairs[k_idx].1;
            if dev > 0.0 {
                rank_sum_pos += avg_rank;
            } else if dev < 0.0 {
                rank_sum_neg += avg_rank;
            } else {
                // Zero deviation: split rank equally to conserve total rank sum T_+ + T_- = k(k+1)/2
                rank_sum_pos += avg_rank * 0.5;
                rank_sum_neg += avg_rank * 0.5;
            }
        }
        i = j;
    }
    (rank_sum_pos, rank_sum_neg)
}

fn compute_trimmed_and_imputed(
    studies: &[Study],
    initial_mean: f64,
    trim_right: bool,
    k0: usize,
) -> (f64, Vec<f64>, Vec<f64>) {
    let mut sorted: Vec<&Study> = studies.iter().collect();
    if trim_right {
        sorted.sort_by(|a, b| {
            let diff_a = a.effect_size - initial_mean;
            let diff_b = b.effect_size - initial_mean;
            diff_b
                .is_finite()
                .cmp(&diff_a.is_finite())
                .then_with(|| diff_b.total_cmp(&diff_a))
                .then_with(|| a.id.cmp(&b.id))
        });
    } else {
        sorted.sort_by(|a, b| {
            let diff_a = a.effect_size - initial_mean;
            let diff_b = b.effect_size - initial_mean;
            diff_a
                .is_finite()
                .cmp(&diff_b.is_finite())
                .reverse()
                .then_with(|| diff_a.total_cmp(&diff_b))
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    let trimmed = &sorted[k0..];
    let trimmed_weights: Vec<f64> = trimmed
        .iter()
        .map(|s| 1.0 / s.standard_error.powi(2))
        .collect();
    let trimmed_sum_w: f64 = trimmed_weights.iter().sum();
    let trimmed_mean = if trimmed_sum_w > 0.0 && trimmed_sum_w.is_finite() {
        trimmed
            .iter()
            .zip(trimmed_weights.iter())
            .map(|(s, w)| s.effect_size * w)
            .sum::<f64>()
            / trimmed_sum_w
    } else {
        initial_mean
    };

    let mut all_effects: Vec<f64> = studies.iter().map(|s| s.effect_size).collect();
    let mut all_variances: Vec<f64> = studies.iter().map(|s| s.standard_error.powi(2)).collect();

    for study in sorted.iter().take(k0) {
        let imputed_effect = 2.0 * trimmed_mean - study.effect_size;
        let imputed_var = study.standard_error.powi(2);
        all_effects.push(imputed_effect);
        all_variances.push(imputed_var);
    }

    (trimmed_mean, all_effects, all_variances)
}

/// Duval & Tweedie (2000) non-parametric Trim-and-Fill estimator for publication bias
#[must_use]
pub fn trim_and_fill(config: &MetaAnalysisConfig, studies: &[Study]) -> BiasTestResult {
    let raw_valid_studies = filter_valid_studies(studies);
    let k = raw_valid_studies.len();
    if k < 3 {
        return BiasTestResult {
            test: "Trim-and-fill".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            interpretation: "Insufficient studies for trim-and-fill (k < 3)".to_string(),
            adjusted_estimate: None,
        };
    }

    let se_scale = median_positive_se(&raw_valid_studies);
    let valid_studies: Vec<Study> = raw_valid_studies
        .iter()
        .map(|s| Study {
            effect_size: s.effect_size / se_scale,
            standard_error: s.standard_error / se_scale,
            ..s.clone()
        })
        .collect();

    let fixed_weights: Vec<f64> = valid_studies
        .iter()
        .map(|s| {
            1.0 / (s.standard_error * s.standard_error)
                .max(super::heterogeneity::RELATIVE_VARIANCE_FLOOR)
        })
        .collect();
    let sum_w: f64 = fixed_weights.iter().sum();
    let initial_mean = if sum_w > 0.0 && sum_w.is_finite() {
        valid_studies
            .iter()
            .zip(fixed_weights.iter())
            .map(|(s, w)| s.effect_size * w)
            .sum::<f64>()
            / sum_w
    } else {
        0.0
    };

    // Duval & Tweedie (2000) iterative L0 estimator until k0 stabilizes (at most k iterations)
    let k_f = k as f64;
    let mut current_mean = initial_mean;
    let mut k0 = 0_usize;
    let mut trim_right = true;
    let mut l0_raw = 0.0_f64;

    for iter in 0..k.max(1) {
        let mut dev_pairs: Vec<(usize, f64, f64)> = valid_studies
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let dev = s.effect_size - current_mean;
                (i, dev, dev.abs())
            })
            .collect();

        dev_pairs.sort_by(|a, b| a.2.total_cmp(&b.2));

        let (rank_sum_pos, rank_sum_neg) = count_wilcoxon_signed_rank_sums(&dev_pairs);
        let (dir_right, t_stat) = if rank_sum_pos >= rank_sum_neg {
            (true, rank_sum_pos)
        } else {
            (false, rank_sum_neg)
        };
        trim_right = dir_right;
        l0_raw = (4.0 * t_stat - k_f * (k_f + 1.0)) / (2.0 * k_f - 1.0).max(1.0);
        let new_k0 = (l0_raw.round() as isize).clamp(0, (k / 2) as isize) as usize;
        if iter > 0 && new_k0 == k0 {
            break;
        }
        k0 = new_k0;
        if k0 == 0 {
            break;
        }
        let (next_mean, _, _) =
            compute_trimmed_and_imputed(&valid_studies, current_mean, trim_right, k0);
        if (next_mean - current_mean).abs() == 0.0 {
            break;
        }
        current_mean = next_mean;
    }

    if k0 == 0 {
        return BiasTestResult {
            test: "Trim-and-fill (Duval & Tweedie)".to_string(),
            statistic: 0.0,
            p_value: 1.0,
            interpretation: "Funnel plot is symmetric (0 missing studies estimated)".to_string(),
            adjusted_estimate: Some(initial_mean * se_scale),
        };
    }

    let (trimmed_mean, all_effects, all_variances) =
        compute_trimmed_and_imputed(&valid_studies, current_mean, trim_right, k0);

    let tau_adj = match config.model {
        MetaAnalysisModel::FixedEffect => 0.0,
        MetaAnalysisModel::RandomEffects | MetaAnalysisModel::Mixed => {
            let pseudo_studies: Vec<Study> = all_effects
                .iter()
                .zip(all_variances.iter())
                .map(|(&eff, &v)| Study {
                    id: String::new(),
                    name: String::new(),
                    effect_size: eff,
                    standard_error: v.sqrt(),
                    sample_size: 1,
                    confidence_interval: None,
                    year: None,
                    source: StudySource::Simulation,
                    metadata: std::collections::HashMap::new(),
                })
                .collect();
            estimate_tau_squared(config, &pseudo_studies, &all_variances)
        }
    };

    let final_weights: Vec<f64> = all_variances.iter().map(|&v| 1.0 / (v + tau_adj)).collect();
    let total_adjusted_w: f64 = final_weights.iter().sum();
    let adjusted_estimate_norm = if total_adjusted_w > 0.0 {
        all_effects
            .iter()
            .zip(final_weights.iter())
            .map(|(eff, w)| eff * w)
            .sum::<f64>()
            / total_adjusted_w
    } else {
        trimmed_mean
    };
    let adjusted_estimate = adjusted_estimate_norm * se_scale;
    let initial_estimate = initial_mean * se_scale;

    let se_l0 = ((k_f * (k_f + 1.0) * (2.0 * k_f + 1.0)) / 24.0).sqrt() / (k_f - 0.5).max(1.0);
    let z_l0 = if se_l0 > 0.0 { l0_raw / se_l0 } else { 0.0 };
    let p_value = 2.0 * (1.0 - normal_cdf(z_l0.abs()));

    BiasTestResult {
        test: "Trim-and-fill (Duval & Tweedie)".to_string(),
        statistic: k0 as f64,
        p_value,
        interpretation: format!(
            "Estimated {} missing studies imputed (adjusted estimate: {:.3} vs unadjusted: {:.3})",
            k0, adjusted_estimate, initial_estimate
        ),
        adjusted_estimate: Some(adjusted_estimate),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bias_empty_and_insufficient_studies() {
        let empty_studies: Vec<Study> = Vec::new();
        let egger = egger_test(&empty_studies);
        assert_eq!(egger.p_value, 1.0);
        let begg = begg_test(&empty_studies);
        assert_eq!(begg.p_value, 1.0);
        let config = MetaAnalysisConfig::default();
        let tf = trim_and_fill(&config, &empty_studies);
        assert_eq!(tf.p_value, 1.0);
    }

    #[test]
    fn test_bias_tests_with_nan_studies() {
        let nan_study = Study {
            id: "nan".to_string(),
            name: "nan".to_string(),
            effect_size: f64::NAN,
            standard_error: f64::NAN,
            sample_size: 10,
            confidence_interval: None,
            year: None,
            source: StudySource::Simulation,
            metadata: std::collections::HashMap::new(),
        };
        let studies = vec![nan_study; 5];
        let egger = egger_test(&studies);
        assert_eq!(egger.p_value, 1.0);
        let begg = begg_test(&studies);
        assert_eq!(begg.p_value, 1.0);
        let config = MetaAnalysisConfig::default();
        let tf = trim_and_fill(&config, &studies);
        assert_eq!(tf.p_value, 1.0);
    }

    #[test]
    fn test_kendall_tau_b_tie_adjusted_variance_matches_scipy() {
        // SciPy v1.18 canonical tied vector:
        // scipy.stats.kendalltau([12, 2, 1, 12, 2], [1, 4, 7, 1, 0])
        // -> statistic = -0.47140452079103173, pvalue = 0.2827454599327748
        let x = [12.0, 2.0, 1.0, 12.0, 2.0];
        let y = [1.0, 4.0, 7.0, 1.0, 0.0];
        let (tau, p) = kendall_tau_b_with_ties(&x, &y).unwrap();
        assert!((tau - (-0.47140452079103173)).abs() < 1e-12, "tau={tau}");
        assert!((p - 0.2827454599327748).abs() < 1e-6, "p={p}");
    }

    #[test]
    fn test_kendall_tau_b_preserves_distinct_micro_scale_values() {
        // Values differing by < 1e-12 must NOT be falsely collapsed as ties
        let x = [1e-13, 2e-13, 3e-13, 4e-13];
        let y = [10e-13, 20e-13, 30e-13, 40e-13];
        let (tau, p) = kendall_tau_b_with_ties(&x, &y).unwrap();
        assert!((tau - 1.0).abs() < 1e-12, "micro-scale tau={tau}");
        assert!(p < 0.1, "micro-scale p={p}");
    }

    #[test]
    fn test_begg_test_and_trim_and_fill_micro_se_and_asymmetry() {
        let mk = |id: &str, eff: f64, se: f64| Study {
            id: id.to_string(),
            name: id.to_string(),
            effect_size: eff,
            standard_error: se,
            sample_size: 20,
            confidence_interval: None,
            year: None,
            source: StudySource::Simulation,
            metadata: std::collections::HashMap::new(),
        };
        let studies = vec![
            mk("s1", 0.1, 1e-8),
            mk("s2", 0.2, 2e-8),
            mk("s3", 0.3, 3e-8),
            mk("s4", 0.9, 9e-8),
        ];
        let begg = begg_test(&studies);
        assert!(begg.statistic.is_finite() && begg.statistic > 0.5);

        let asym = vec![
            mk("a1", 0.1, 0.05),
            mk("a2", 0.15, 0.06),
            mk("a3", 0.2, 0.07),
            mk("a4", 0.8, 0.25),
            mk("a5", 1.1, 0.30),
        ];
        let tf = trim_and_fill(&MetaAnalysisConfig::default(), &asym);
        assert!(tf.adjusted_estimate.is_some());
        assert!(tf.statistic >= 0.0);

        let egger_res = test_publication_bias(
            &MetaAnalysisConfig {
                bias_test: PublicationBiasTest::Egger,
                ..Default::default()
            },
            &asym,
        );
        assert_eq!(egger_res.len(), 1);
        let begg_res = test_publication_bias(
            &MetaAnalysisConfig {
                bias_test: PublicationBiasTest::Begg,
                ..Default::default()
            },
            &asym,
        );
        assert_eq!(begg_res.len(), 1);
        let tf_res = test_publication_bias(
            &MetaAnalysisConfig {
                bias_test: PublicationBiasTest::TrimAndFill,
                model: MetaAnalysisModel::RandomEffects,
                ..Default::default()
            },
            &asym,
        );
        assert_eq!(tf_res.len(), 1);
        assert!(test_publication_bias(
            &MetaAnalysisConfig {
                bias_test: PublicationBiasTest::None,
                ..Default::default()
            },
            &asym,
        )
        .is_empty());
    }

    #[test]
    fn test_bias_tests_bidirectional_scale_invariance() {
        let base_pts = [
            (0.10, 0.05),
            (0.16, 0.07),
            (0.28, 0.11),
            (0.85, 0.28),
            (1.15, 0.35),
        ];
        let mk_scaled = |c: f64| -> Vec<Study> {
            base_pts
                .iter()
                .enumerate()
                .map(|(i, &(y, se))| Study {
                    id: format!("b{i}"),
                    name: format!("B{i}"),
                    effect_size: y * c,
                    standard_error: se * c,
                    sample_size: 30,
                    confidence_interval: None,
                    year: None,
                    source: StudySource::Empirical,
                    metadata: std::collections::HashMap::new(),
                })
                .collect()
        };
        let unit = mk_scaled(1.0);
        let eg_u = egger_test(&unit);
        let bg_u = begg_test(&unit);
        let tf_u = trim_and_fill(&MetaAnalysisConfig::default(), &unit);
        assert!(eg_u.statistic.abs() > 0.1);

        for &c in &[1e-30_f64, 1e30_f64] {
            let scaled = mk_scaled(c);
            let eg_s = egger_test(&scaled);
            assert!(
                (eg_s.statistic - eg_u.statistic).abs() < 1e-10
                    && (eg_s.p_value - eg_u.p_value).abs() < 1e-10,
                "Egger scale {c} drifted: {:?} vs {:?}",
                eg_s,
                eg_u
            );
            let bg_s = begg_test(&scaled);
            assert!(
                (bg_s.statistic - bg_u.statistic).abs() < 1e-10
                    && (bg_s.p_value - bg_u.p_value).abs() < 1e-10,
                "Begg scale {c} drifted"
            );
            let tf_s = trim_and_fill(&MetaAnalysisConfig::default(), &scaled);
            assert!(
                (tf_s.statistic - tf_u.statistic).abs() < 1e-10
                    && ((tf_s.adjusted_estimate.unwrap() / c) - tf_u.adjusted_estimate.unwrap())
                        .abs()
                        < 1e-10,
                "Trim-and-fill scale {c} drifted"
            );
        }
    }
}
