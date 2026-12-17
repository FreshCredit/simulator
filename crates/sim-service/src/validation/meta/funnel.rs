//! Funnel plot generation
//!
//! Creates data for funnel plot visualization to assess publication bias.

use super::types::*;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Funnel plot generator
#[derive(Debug)]
pub struct FunnelPlot;

fn safe_precision_from_se(se: f64) -> f64 {
    if se.is_finite() && se > f64::MIN_POSITIVE {
        let inv = 1.0 / se;
        if inv.is_finite() {
            inv
        } else {
            0.0
        }
    } else {
        0.0
    }
}

impl FunnelPlot {
    /// Create a new funnel plot generator
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Generate funnel plot data
    #[must_use]
    pub fn generate(&self, result: &MetaAnalysisResult) -> FunnelPlotData {
        // Study points
        let studies: Vec<FunnelStudy> = result
            .study_results
            .iter()
            .map(|sr| FunnelStudy {
                id: sr.study_id.clone(),
                effect_size: sr.effect_size,
                standard_error: sr.standard_error,
                precision: safe_precision_from_se(sr.standard_error),
            })
            .collect();
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001

        // Adapt SE axis to observed study standard errors (avoid clipping micro/macro SE studies).
        let max_se = studies
            .iter()
            .map(|s| s.standard_error)
            .filter(|se| se.is_finite() && *se > 0.0)
            .fold(0.0_f64, f64::max);
        let se_upper = if max_se > 0.0 { max_se * 1.05 } else { 0.20 };
        let pooled = result.pooled_effect;
        let se_values: Vec<f64> = (1..=20).map(|i| (i as f64 / 20.0) * se_upper).collect();

        let z_ci = super::dist::z_critical(result.config.confidence_level);
        let pseudo_ci_lower: Vec<(f64, f64)> = se_values
            .iter()
            .map(|se| (*se, pooled - z_ci * se))
            .collect();
        let pseudo_ci_upper: Vec<(f64, f64)> = se_values
            .iter()
            .map(|se| (*se, pooled + z_ci * se))
            .collect();

        // Asymmetry test result
        let asymmetry_test = result.bias_tests.first().cloned();

        FunnelPlotData {
            studies,
            pooled_effect: pooled,
            pseudo_ci_lower,
            pseudo_ci_upper,
            asymmetry_test,
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate with Peters et al. (2008) null-centered significance contours (`0 ± z_{1 - α/2} * SE`).
    #[must_use]
    pub fn generate_contour(
        &self,
        result: &MetaAnalysisResult,
        contours: &[f64],
    ) -> FunnelPlotData {
        let mut data = self.generate(result);
        let alpha = contours
            .iter()
            .copied()
            .find(|a| a.is_finite() && *a > 0.0 && *a < 1.0)
            .unwrap_or(0.05);
        let z = super::dist::normal_quantile(1.0 - alpha / 2.0);
        data.pseudo_ci_lower = data
            .pseudo_ci_lower
            .iter()
            .map(|&(se, _)| (se, -z * se))
            .collect();
        data.pseudo_ci_upper = data
            .pseudo_ci_upper
            .iter()
            .map(|&(se, _)| (se, z * se))
            .collect();
        data
    }

    /// Calculate trim-and-fill adjusted studies via [`super::bias::trim_and_fill_outcome`]
    /// (unified backend for [`super::bias::trim_and_fill`]).
    #[must_use]
    pub fn trim_and_fill(&self, result: &MetaAnalysisResult) -> Vec<FunnelStudy> {
        let original: Vec<FunnelStudy> = result
            .study_results
            .iter()
            .map(|sr| FunnelStudy {
                id: sr.study_id.clone(),
                effect_size: sr.effect_size,
                standard_error: sr.standard_error,
                precision: safe_precision_from_se(sr.standard_error),
            })
            .collect();

        let studies: Vec<Study> = result
            .study_results
            .iter()
            .map(|sr| Study {
                id: sr.study_id.clone(),
                name: sr.study_id.clone(),
                effect_size: sr.effect_size,
                standard_error: sr.standard_error,
                sample_size: 1,
                confidence_interval: None,
                year: None,
                source: StudySource::Simulation,
                metadata: std::collections::HashMap::new(),
            })
            .collect();

        let outcome = super::bias::trim_and_fill_outcome(&result.config, &studies);
        if outcome.k0 == 0 || original.is_empty() {
            return original;
        }

        let imputed_additions: Vec<FunnelStudy> = outcome
            .imputed_points
            .into_iter()
            .enumerate()
            .map(|(i, (effect_size, standard_error))| FunnelStudy {
                id: format!("imputed_{i}"),
                effect_size,
                standard_error,
                precision: safe_precision_from_se(standard_error),
            })
            .collect();
        let mut imputed = original;
        imputed.extend(imputed_additions);
        imputed
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Detect funnel asymmetry via precision-weighted Egger regression (`1 - p_value`).
    #[must_use]
    pub fn detect_asymmetry_score(&self, studies: &[FunnelStudy]) -> f64 {
        let converted: Vec<Study> = studies
            .iter()
            .map(|s| Study {
                id: s.id.clone(),
                name: s.id.clone(),
                effect_size: s.effect_size,
                standard_error: s.standard_error,
                sample_size: 1,
                confidence_interval: None,
                year: None,
                source: StudySource::Simulation,
                metadata: std::collections::HashMap::new(),
            })
            .collect();
        let egger = super::bias::egger_test(&converted);
        (1.0 - egger.p_value).clamp(0.0, 1.0)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate radial plot data (alternative to funnel)
    #[must_use]
    pub fn radial_plot(&self, result: &MetaAnalysisResult) -> Vec<(f64, f64)> {
        // Convert to radial coordinates
        result
            .study_results
            .iter()
            .filter_map(|sr| {
                let se = if sr.standard_error.is_finite() && sr.standard_error > f64::MIN_POSITIVE {
                    sr.standard_error
                } else {
                    1e-6
                };
                if !sr.effect_size.is_finite() || !result.pooled_effect.is_finite() {
                    return None;
                }
                let theta = (sr.effect_size / se) - (result.pooled_effect / se);
                let r = safe_precision_from_se(se);
                (theta.is_finite() && r.is_finite()).then_some((theta, r))
            })
            .collect()
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for FunnelPlot {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_meta_result() -> MetaAnalysisResult {
        MetaAnalysisResult {
            config: MetaAnalysisConfig::default(),
            k: 5,
            total_n: 500,
            pooled_effect: 0.5,
            pooled_se: 0.05,
            confidence_interval: (0.4, 0.6),
            prediction_interval: None,
            heterogeneity: HeterogeneityStats {
                q: 8.0,
                df: 4,
                q_pvalue: 0.1,
                i_squared: 30.0,
                h_squared: 1.4,
                tau_squared: 0.02,
                tau: 0.14,
                // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            },
            bias_tests: vec![BiasTestResult {
                test: "Egger".to_string(),
                statistic: 1.5,
                p_value: 0.2,
                interpretation: "No significant bias".to_string(),
                adjusted_estimate: None,
            }],
            study_results: (0..5)
                .map(|i| StudyResult {
                    study_id: format!("s{i}"),
                    effect_size: 0.4 + i as f64 * 0.05,
                    standard_error: 0.1 - i as f64 * 0.01,
                    weight: 0.2,
                    weight_percent: 20.0,
                    q_contribution: 1.0,
                })
                .collect(),
            model_fit: ModelFitStats {
                log_likelihood: None,
                aic: None,
                bic: None,
                r_squared: None,
            },
        }
    }

    #[test]
    fn test_funnel_plot_generation() {
        let plot = FunnelPlot::new();
        let result = create_test_meta_result();

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let data = plot.generate(&result);

        assert_eq!(data.studies.len(), 5);
        assert!(!data.pseudo_ci_lower.is_empty());
        assert!(!data.pseudo_ci_upper.is_empty());
        assert!(data.asymmetry_test.is_some());
    }

    #[test]
    fn test_trim_and_fill() {
        let plot = FunnelPlot::new();
        let result = create_test_meta_result();

        let adjusted = plot.trim_and_fill(&result);

        // Should have original studies
        assert!(adjusted.len() >= 5);
    }

    #[test]
    fn test_radial_plot() {
        let plot = FunnelPlot::new();
        let result = create_test_meta_result();

        let radial = plot.radial_plot(&result);

        assert_eq!(radial.len(), 5);
    }

    #[test]
    fn test_contour_and_adaptive_se_and_duval_tweedie_symmetry() {
        let plot = FunnelPlot::new();
        let mut res = create_test_meta_result();
        for (i, s) in res.study_results.iter_mut().enumerate() {
            s.standard_error = 1.0 + i as f64 * 0.25;
        }
        let data = plot.generate(&res);
        assert!(data.pseudo_ci_upper.last().unwrap().0 > 2.0);
        let contour = plot.generate_contour(&res, &[0.01]);
        let (se_last, hi_last) = contour.pseudo_ci_upper.last().unwrap();
        let (_, lo_last) = contour.pseudo_ci_lower.last().unwrap();
        assert!((*hi_last + *lo_last).abs() < 1e-12);
        assert!(*hi_last / *se_last > 2.5);
        assert!(plot.detect_asymmetry_score(&data.studies).is_finite());
    }

    #[test]
    fn test_funnel_plot_guards_nan_and_subnormal_standard_errors() {
        let plot = FunnelPlot::new();
        let mut res = create_test_meta_result();
        res.study_results[0].standard_error = f64::NAN;
        res.study_results[1].standard_error = 1e-320;
        let data = plot.generate(&res);
        assert!(data.studies.iter().all(|s| s.precision.is_finite()));
        assert!(plot
            .radial_plot(&res)
            .iter()
            .all(|(x, y)| x.is_finite() && y.is_finite()));
    }
}
