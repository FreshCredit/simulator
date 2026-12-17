//! Meta-analysis computation
//!
//! Implements fixed-effect and random-effects meta-analysis models.

use super::types::*;
use tracing::{debug, info};

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Meta-analysis calculator
#[derive(Debug)]
pub struct MetaAnalyzer {
    config: MetaAnalysisConfig,
}

impl MetaAnalyzer {
    /// Create a new meta-analyzer
    #[must_use]
    pub const fn new(config: MetaAnalysisConfig) -> Self {
        Self { config }
    }

    /// Read-only access to the analyzer configuration.
    #[must_use]
    pub const fn config(&self) -> &MetaAnalysisConfig {
        &self.config
    }

    fn build_empty_result(&self) -> MetaAnalysisResult {
        MetaAnalysisResult {
            config: self.config.clone(),
            k: 0,
            total_n: 0,
            pooled_effect: 0.0,
            pooled_se: 0.0,
            confidence_interval: (0.0, 0.0),
            prediction_interval: None,
            heterogeneity: HeterogeneityStats {
                q: 0.0,
                df: 0,
                q_pvalue: 1.0,
                i_squared: 0.0,
                h_squared: 1.0,
                tau_squared: 0.0,
                tau: 0.0,
            },
            bias_tests: Vec::new(),
            study_results: Vec::new(),
            model_fit: ModelFitStats {
                log_likelihood: None,
                aic: None,
                bic: None,
                r_squared: None,
            },
        }
    }

    fn filter_valid_studies(studies: &[Study]) -> Vec<Study> {
        studies
            .iter()
            .filter(|s| {
                s.effect_size.is_finite() && s.standard_error.is_finite() && s.standard_error > 0.0
            })
            .cloned()
            .collect()
    }

    fn calculate_study_weights(variances: &[f64], tau_squared: f64) -> (Vec<f64>, f64) {
        let weights: Vec<f64> = variances.iter().map(|v| 1.0 / (v + tau_squared)).collect();
        let sum_weights: f64 = weights.iter().sum();
        (weights, sum_weights)
    }

    fn calculate_weighted_mean_effect(studies: &[Study], weights: &[f64], sum_weights: f64) -> f64 {
        if sum_weights > 0.0 {
            studies
                .iter()
                .zip(weights.iter())
                .map(|(s, w)| s.effect_size * w)
                .sum::<f64>()
                / sum_weights
        } else {
            0.0
        }
    }

    fn calculate_pooled_se(sum_weights: f64) -> f64 {
        if sum_weights > 0.0 {
            (1.0 / sum_weights).sqrt()
        } else {
            0.0
        }
    }

    fn calculate_prediction_interval_scaled(
        &self,
        pooled_effect: f64,
        norm_pooled_se: f64,
        tau_norm: f64,
        se_scale: f64,
        k: usize,
    ) -> Option<(f64, f64)> {
        if matches!(
            self.config.model,
            MetaAnalysisModel::RandomEffects | MetaAnalysisModel::Mixed
        ) && k >= 3
        {
            let pi_se = norm_pooled_se.hypot(tau_norm.max(0.0).sqrt()) * se_scale;
            let df = (k - 2) as f64;
            let t_critical =
                self.student_t_quantile(1.0 - (1.0 - self.config.confidence_level) / 2.0, df);
            Some((
                pooled_effect - t_critical * pi_se,
                pooled_effect + t_critical * pi_se,
            ))
        } else {
            None
        }
    }

    fn build_individual_study_results(
        studies: &[Study],
        norm_effects: &[f64],
        norm_variances: &[f64],
        norm_weights: &[f64],
        norm_sum_weights: f64,
        se_scale: f64,
    ) -> Vec<StudyResult> {
        let fixed_weights: Vec<f64> = norm_variances
            .iter()
            .map(|&v| 1.0 / v.max(super::heterogeneity::RELATIVE_VARIANCE_FLOOR))
            .collect();
        let sum_fe: f64 = fixed_weights.iter().sum();
        let mean_fe = if sum_fe.is_finite() && sum_fe > 0.0 {
            norm_effects
                .iter()
                .zip(fixed_weights.iter())
                .map(|(&y, &w)| y * w)
                .sum::<f64>()
                / sum_fe
        } else {
            0.0
        };
        studies
            .iter()
            .zip(
                norm_effects
                    .iter()
                    .zip(norm_weights.iter().zip(fixed_weights.iter())),
            )
            .map(|(s, (&y_norm, (&w_norm, &w_fe)))| {
                let w_percent = if norm_sum_weights.is_finite() && norm_sum_weights > 0.0 {
                    100.0 * w_norm / norm_sum_weights
                } else {
                    0.0
                };
                // Cochran's Q decomposition: Q_i = w_{i,FE} * (y_i - \hat{\mu}_{FE})^2 so \sum Q_i == Q
                let q_contrib = w_fe * (y_norm - mean_fe).powi(2);
                let weight = (w_norm / se_scale) / se_scale;
                StudyResult {
                    study_id: s.id.clone(),
                    effect_size: s.effect_size,
                    standard_error: s.standard_error,
                    weight,
                    weight_percent: w_percent,
                    q_contribution: q_contrib,
                }
            })
            .collect()
    }

    /// Run meta-analysis on studies
    pub fn analyze(&self, studies: &[Study]) -> MetaAnalysisResult {
        info!("Running meta-analysis with {} studies", studies.len());

        let valid_studies = Self::filter_valid_studies(studies);
        let studies = if valid_studies.len() < studies.len() {
            &valid_studies[..]
        } else {
            studies
        };

        if studies.is_empty() {
            return self.build_empty_result();
        }

        let k = studies.len();
        let total_n: usize = studies.iter().map(|s| s.sample_size).sum();

        let mut ses: Vec<f64> = studies
            .iter()
            .map(|s| s.standard_error)
            .filter(|se| se.is_finite() && *se > 0.0)
            .collect();
        ses.sort_by(f64::total_cmp);
        let se_scale = ses.get(ses.len() / 2).copied().unwrap_or(1.0);

        let norm_studies: Vec<Study> = studies
            .iter()
            .map(|s| Study {
                effect_size: s.effect_size / se_scale,
                standard_error: s.standard_error / se_scale,
                ..s.clone()
            })
            .collect();
        let norm_effects: Vec<f64> = norm_studies.iter().map(|s| s.effect_size).collect();
        let norm_variances: Vec<f64> = norm_studies
            .iter()
            .map(|s| {
                (s.standard_error * s.standard_error)
                    .max(super::heterogeneity::RELATIVE_VARIANCE_FLOOR)
            })
            .collect();

        let tau_norm = match self.config.model {
            MetaAnalysisModel::FixedEffect => 0.0,
            MetaAnalysisModel::RandomEffects | MetaAnalysisModel::Mixed => {
                self.estimate_tau_squared(&norm_studies, &norm_variances)
            }
        };
        let tau_squared = if tau_norm <= 0.0 || !tau_norm.is_finite() {
            0.0
        } else {
            (tau_norm * se_scale) * se_scale
        };
        let tau_abs = tau_norm.max(0.0).sqrt() * se_scale;

        debug!("Estimated tau² = {}", tau_squared);

        let (norm_weights, norm_sum_weights) =
            Self::calculate_study_weights(&norm_variances, tau_norm);
        let pooled_effect =
            Self::calculate_weighted_mean_effect(&norm_studies, &norm_weights, norm_sum_weights)
                * se_scale;
        let norm_pooled_se = Self::calculate_pooled_se(norm_sum_weights);
        let pooled_se = norm_pooled_se * se_scale;

        let z_critical = self.z_critical(self.config.confidence_level);
        let ci_lower = pooled_effect - z_critical * pooled_se;
        let ci_upper = pooled_effect + z_critical * pooled_se;

        let prediction_interval = self.calculate_prediction_interval_scaled(
            pooled_effect,
            norm_pooled_se,
            tau_norm,
            se_scale,
            k,
        );

        let mut heterogeneity =
            self.calculate_heterogeneity(&norm_studies, &norm_weights, &norm_variances, tau_norm);
        heterogeneity.tau_squared = tau_squared;
        heterogeneity.tau = tau_abs;

        let study_results = Self::build_individual_study_results(
            studies,
            &norm_effects,
            &norm_variances,
            &norm_weights,
            norm_sum_weights,
            se_scale,
        );

        let bias_tests = self.test_publication_bias(studies);
        let model_fit = super::heterogeneity::calculate_model_fit_from_norm(
            &self.config,
            studies,
            pooled_effect,
            tau_norm,
            se_scale,
        );

        MetaAnalysisResult {
            config: self.config.clone(),
            k,
            total_n,
            pooled_effect,
            pooled_se,
            confidence_interval: (ci_lower, ci_upper),
            prediction_interval,
            heterogeneity,
            bias_tests,
            study_results,
            model_fit,
        }
    }

    /// Estimate between-study variance (tau²)
    #[must_use]
    pub fn estimate_tau_squared(&self, studies: &[Study], variances: &[f64]) -> f64 {
        super::heterogeneity::estimate_tau_squared(&self.config, studies, variances)
    }

    /// Calculate heterogeneity statistics
    fn calculate_heterogeneity(
        &self,
        studies: &[Study],
        weights: &[f64],
        variances: &[f64],
        tau_squared: f64,
    ) -> HeterogeneityStats {
        super::heterogeneity::calculate_heterogeneity(studies, weights, variances, tau_squared)
    }

    /// Test for publication bias
    fn test_publication_bias(&self, studies: &[Study]) -> Vec<BiasTestResult> {
        super::bias::test_publication_bias(&self.config, studies)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Compare simulation vs empirical meta-analyses
    #[must_use]
    pub fn compare_simulation_empirical(
        &self,
        empirical_studies: &[Study],
        simulation_studies: &[Study],
    ) -> SimulationEmpiricalComparison {
        super::comparison::compare_simulation_empirical(self, empirical_studies, simulation_studies)
    }

    /// Critical z-value using rational approximation of inverse normal CDF
    #[must_use]
    pub fn z_critical(&self, confidence: f64) -> f64 {
        super::dist::z_critical(confidence)
    }

    /// Student's t quantile function
    #[must_use]
    pub fn student_t_quantile(&self, p: f64, df: f64) -> f64 {
        super::dist::student_t_quantile(p, df)
    }

    /// Chi-square cumulative distribution function
    #[must_use]
    pub fn chi_square_cdf(&self, x: f64, df: f64) -> f64 {
        super::dist::chi_square_cdf(x, df)
    }

    /// Student's t cumulative distribution function
    #[must_use]
    pub fn student_t_cdf(&self, t: f64, df: f64) -> f64 {
        super::dist::student_t_cdf(t, df)
    }

    /// Standard normal CDF
    #[must_use]
    pub fn normal_cdf(&self, z: f64) -> f64 {
        super::dist::normal_cdf(z)
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for MetaAnalyzer {
    fn default() -> Self {
        Self::new(MetaAnalysisConfig::default())
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn create_test_studies() -> Vec<Study> {
        vec![
            Study {
                id: "1".to_string(),
                name: "Study 1".to_string(),
                effect_size: 0.5,
                standard_error: 0.1,
                sample_size: 100,
                confidence_interval: None,
                year: Some(2020),
                source: StudySource::Empirical,
                metadata: HashMap::new(),
            },
            Study {
                id: "2".to_string(),
                name: "Study 2".to_string(),
                effect_size: 0.6,
                standard_error: 0.12,
                sample_size: 80,
                confidence_interval: None,
                year: Some(2021),
                source: StudySource::Empirical,
                metadata: HashMap::new(),
            },
            Study {
                id: "3".to_string(),
                // TAG: surface=simulation owner=research-team rule=SIM-001
                name: "Study 3".to_string(),
                effect_size: 0.4,
                standard_error: 0.08,
                sample_size: 150,
                confidence_interval: None,
                year: Some(2022),
                source: StudySource::Simulation,
                metadata: HashMap::new(),
            },
        ]
    }

    #[test]
    fn test_meta_analysis() {
        let config = MetaAnalysisConfig::default();
        let analyzer = MetaAnalyzer::new(config);
        let studies = create_test_studies();

        let result = analyzer.analyze(&studies);

        assert_eq!(result.k, 3);
        assert!(result.pooled_effect > 0.4 && result.pooled_effect < 0.6);
        assert!(result.heterogeneity.i_squared >= 0.0);
    }

    #[test]
    fn test_simulation_empirical_comparison() {
        let config = MetaAnalysisConfig::default();
        let analyzer = MetaAnalyzer::new(config);

        let empirical = vec![Study {
            id: "e1".to_string(),
            name: "Empirical 1".to_string(),
            effect_size: 0.5,
            standard_error: 0.1,
            sample_size: 100,
            confidence_interval: None,
            year: None,
            source: StudySource::Empirical,
            metadata: HashMap::new(),
        }];

        // TAG: surface=simulation owner=research-team rule=SIM-001
        let simulation = vec![Study {
            id: "s1".to_string(),
            name: "Simulation 1".to_string(),
            effect_size: 0.52,
            standard_error: 0.08,
            sample_size: 1000,
            confidence_interval: None,
            year: None,
            source: StudySource::Simulation,
            metadata: HashMap::new(),
        }];

        let comparison = analyzer.compare_simulation_empirical(&empirical, &simulation);

        assert!(comparison.comparison.effect_difference.abs() < 0.1);
    }

    #[test]
    fn test_fixed_effect() {
        let config = MetaAnalysisConfig {
            model: MetaAnalysisModel::FixedEffect,
            ..Default::default()
        };
        let analyzer = MetaAnalyzer::new(config);
        let studies = create_test_studies();

        let result = analyzer.analyze(&studies);
        assert_eq!(result.heterogeneity.tau_squared, 0.0);
        assert!(result.prediction_interval.is_none());
    }

    #[test]
    fn test_random_effects() {
        let config = MetaAnalysisConfig {
            model: MetaAnalysisModel::RandomEffects,
            ..Default::default()
        };
        let analyzer = MetaAnalyzer::new(config);
        let studies = create_test_studies();

        let result = analyzer.analyze(&studies);
        assert!(result.prediction_interval.is_some());
    }

    #[test]
    fn test_prediction_interval_none_when_k_less_than_three() {
        let config = MetaAnalysisConfig {
            model: MetaAnalysisModel::RandomEffects,
            ..Default::default()
        };
        let analyzer = MetaAnalyzer::new(config);
        let studies = vec![
            create_test_studies()[0].clone(),
            create_test_studies()[1].clone(),
        ];
        let result = analyzer.analyze(&studies);
        assert_eq!(result.k, 2);
        assert!(
            result.prediction_interval.is_none(),
            "Random-effects prediction interval requires k >= 3 studies"
        );
    }

    #[test]
    fn test_reml_and_ml_heterogeneity_methods() {
        let studies = create_test_studies();

        let reml_analyzer = MetaAnalyzer::new(MetaAnalysisConfig {
            heterogeneity_method: HeterogeneityMethod::REML,
            ..Default::default()
        });
        let reml_res = reml_analyzer.analyze(&studies);
        assert!(reml_res.heterogeneity.tau_squared >= 0.0);

        let ml_analyzer = MetaAnalyzer::new(MetaAnalysisConfig {
            heterogeneity_method: HeterogeneityMethod::MaximumLikelihood,
            ..Default::default()
        });
        let ml_res = ml_analyzer.analyze(&studies);
        assert!(ml_res.heterogeneity.tau_squared >= 0.0);
    }

    #[test]
    fn test_exact_chisquare_cdf_boundaries() {
        let analyzer = MetaAnalyzer::default();

        // Exact zero at x = 0 for nu = 1 and nu = 2
        assert_eq!(analyzer.chi_square_cdf(0.0, 1.0), 0.0);
        assert_eq!(analyzer.chi_square_cdf(0.0, 2.0), 0.0);
        assert!(analyzer.chi_square_cdf(1e-12, 1.0) < 1e-5);

        // Exact closed form for nu = 2: 1 - exp(-x / 2)
        // At x = 2.0: 1 - exp(-1) = 0.6321205588
        let val2 = analyzer.chi_square_cdf(2.0, 2.0);
        let expected = 1.0 - (-1.0f64).exp();
        assert!((val2 - expected).abs() < 1e-6);

        // For nu = 1: 2 * Phi(1) - 1 at x = 1 (z = 1) -> 0.682689
        let val1 = analyzer.chi_square_cdf(1.0, 1.0);
        assert!((val1 - 0.682689).abs() < 0.005);
    }

    #[test]
    fn test_begg_and_trim_fill_tie_safety() {
        let analyzer = MetaAnalyzer::new(MetaAnalysisConfig {
            bias_test: PublicationBiasTest::Begg,
            ..Default::default()
        });

        // Identical standard errors (tie handling)
        let tied_studies = vec![
            Study {
                id: "1".to_string(),
                name: "1".to_string(),
                effect_size: 0.2,
                standard_error: 0.1,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Simulation,
                metadata: HashMap::new(),
            },
            Study {
                id: "2".to_string(),
                name: "2".to_string(),
                effect_size: 0.3,
                standard_error: 0.1,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Simulation,
                metadata: HashMap::new(),
            },
            Study {
                id: "3".to_string(),
                name: "3".to_string(),
                effect_size: 0.4,
                standard_error: 0.1,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Simulation,
                metadata: HashMap::new(),
            },
        ];

        let res = analyzer.analyze(&tied_studies);
        assert_eq!(res.bias_tests.len(), 1);
        assert_eq!(res.bias_tests[0].statistic, 0.0);
        assert_eq!(res.bias_tests[0].p_value, 1.0);
    }

    #[test]
    fn test_meta_analysis_trim_and_fill_respects_estimator_and_single_study() {
        let single_study = vec![Study {
            id: "1".to_string(),
            name: "1".to_string(),
            effect_size: 0.5,
            standard_error: 0.1,
            sample_size: 100,
            confidence_interval: None,
            year: None,
            source: StudySource::Simulation,
            metadata: HashMap::new(),
        }];

        let analyzer = MetaAnalyzer::new(MetaAnalysisConfig {
            model: MetaAnalysisModel::RandomEffects,
            heterogeneity_method: HeterogeneityMethod::REML,
            bias_test: PublicationBiasTest::TrimAndFill,
            ..Default::default()
        });

        let res = analyzer.analyze(&single_study);
        assert_eq!(res.k, 1);
        assert_eq!(res.heterogeneity.tau_squared, 0.0);
        assert_eq!(res.bias_tests.len(), 1);
        assert!(res.bias_tests[0].interpretation.contains("Insufficient"));

        let studies = create_test_studies();
        let res_reml = analyzer.analyze(&studies);
        assert_eq!(res_reml.k, 3);
        assert!(!res_reml.bias_tests.is_empty());
    }

    #[test]
    fn test_cochran_q_contributions_sum_to_overall_q_under_random_effects() {
        let heterogeneous_studies = vec![
            Study {
                id: "h1".to_string(),
                name: "H1".to_string(),
                effect_size: 0.15,
                standard_error: 0.08,
                sample_size: 200,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: HashMap::new(),
            },
            Study {
                id: "h2".to_string(),
                name: "H2".to_string(),
                effect_size: 0.95,
                standard_error: 0.10,
                sample_size: 160,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: HashMap::new(),
            },
            Study {
                id: "h3".to_string(),
                name: "H3".to_string(),
                effect_size: -0.25,
                standard_error: 0.12,
                sample_size: 120,
                confidence_interval: None,
                year: None,
                source: StudySource::Simulation,
                metadata: HashMap::new(),
            },
            Study {
                id: "h4".to_string(),
                name: "H4".to_string(),
                effect_size: 0.60,
                standard_error: 0.07,
                sample_size: 260,
                confidence_interval: None,
                year: None,
                source: StudySource::Experimental,
                metadata: HashMap::new(),
            },
        ];

        for method in [
            HeterogeneityMethod::DerSimonianLaird,
            HeterogeneityMethod::REML,
            HeterogeneityMethod::MaximumLikelihood,
            HeterogeneityMethod::Hedges,
            HeterogeneityMethod::HunterSchmidt,
        ] {
            let analyzer = MetaAnalyzer::new(MetaAnalysisConfig {
                model: MetaAnalysisModel::RandomEffects,
                heterogeneity_method: method,
                ..Default::default()
            });
            let res = analyzer.analyze(&heterogeneous_studies);
            assert!(
                res.heterogeneity.tau_squared > 0.05,
                "expected positive tau^2 for {method:?}"
            );
            let sum_qi: f64 = res.study_results.iter().map(|sr| sr.q_contribution).sum();
            assert!(
                (sum_qi - res.heterogeneity.q).abs() < 1e-11,
                "Cochran Q decomposition failed for {method:?}: sum(Q_i)={sum_qi} != Q={}",
                res.heterogeneity.q
            );
        }
    }

    #[test]
    fn test_meta_analysis_viechtbauer_reml_oracle_and_bidirectional_scale_equivariance() {
        // Viechtbauer metafor reference dataset (tips:convergence_problems_rma Example 1):
        // yi = [-0.47, -1.56, 0.18, 0.88, 0.74, 0.89, -0.05, 0.52, 2.08, 0.81]
        // vi = [0.663, 0.660, 0.125, 0.068, 0.971, 0.094, 0.509, 0.887, 0.704, 0.556]
        // metafor REML tau^2 = 0.19878
        let yi: [f64; 10] = [
            -0.47, -1.56, 0.18, 0.88, 0.74, 0.89, -0.05, 0.52, 2.08, 0.81,
        ];
        let vi: [f64; 10] = [
            0.663, 0.660, 0.125, 0.068, 0.971, 0.094, 0.509, 0.887, 0.704, 0.556,
        ];
        let mk_studies = |scale: f64| -> Vec<Study> {
            yi.iter()
                .zip(vi.iter())
                .enumerate()
                .map(|(idx, (&y, &v))| Study {
                    id: format!("v{idx}"),
                    name: format!("V{idx}"),
                    effect_size: y * scale,
                    standard_error: v.sqrt() * scale,
                    sample_size: 40,
                    confidence_interval: None,
                    year: None,
                    source: StudySource::Empirical,
                    metadata: HashMap::new(),
                })
                .collect()
        };
        let base_studies = mk_studies(1.0);
        let analyzer_reml = MetaAnalyzer::new(MetaAnalysisConfig {
            model: MetaAnalysisModel::RandomEffects,
            heterogeneity_method: HeterogeneityMethod::REML,
            ..Default::default()
        });
        let base = analyzer_reml.analyze(&base_studies);
        assert!(
            (base.heterogeneity.tau_squared - 0.198_78).abs() < 5e-4,
            "Viechtbauer REML tau^2 expected ~0.19878, got {}",
            base.heterogeneity.tau_squared
        );

        for method in [
            HeterogeneityMethod::DerSimonianLaird,
            HeterogeneityMethod::REML,
            HeterogeneityMethod::MaximumLikelihood,
        ] {
            let az = MetaAnalyzer::new(MetaAnalysisConfig {
                model: MetaAnalysisModel::RandomEffects,
                heterogeneity_method: method,
                ..Default::default()
            });
            let u = az.analyze(&base_studies);
            let k = u.k as f64;
            let k_eff = if matches!(method, HeterogeneityMethod::REML) {
                k - 1.0
            } else {
                k
            };
            for &c in &[1e-30_f64, 1e30_f64] {
                let s = az.analyze(&mk_studies(c));
                assert!(
                    ((s.pooled_effect / c) - u.pooled_effect).abs() < 1e-11,
                    "{method:?} scale {c} pooled_effect drifted"
                );
                assert!(
                    ((s.pooled_se / c) - u.pooled_se).abs() < 1e-11,
                    "{method:?} scale {c} pooled_se drifted"
                );
                assert!(
                    ((s.heterogeneity.tau_squared / (c * c)) - u.heterogeneity.tau_squared).abs()
                        < 1e-10,
                    "{method:?} scale {c} tau^2 drifted"
                );
                assert!(
                    (s.heterogeneity.q - u.heterogeneity.q).abs() < 1e-10,
                    "{method:?} scale {c} Q drifted"
                );
                assert!(
                    (s.heterogeneity.i_squared - u.heterogeneity.i_squared).abs() < 1e-10,
                    "{method:?} scale {c} I^2 drifted"
                );
                let ll_u = u.model_fit.log_likelihood.unwrap();
                let ll_s = s.model_fit.log_likelihood.unwrap();
                assert!(
                    (ll_s - (ll_u - k_eff * c.ln())).abs() < 1e-9,
                    "{method:?} scale {c} log_likelihood Jacobian drifted: {ll_s} vs {}",
                    ll_u - k_eff * c.ln()
                );
            }
        }
    }

    #[test]
    fn test_meta_analysis_extreme_250_scale_weights_pi_tau_and_fixed_effect() {
        let base_studies = create_test_studies();
        for model in [
            MetaAnalysisModel::FixedEffect,
            MetaAnalysisModel::RandomEffects,
        ] {
            let az = MetaAnalyzer::new(MetaAnalysisConfig {
                model,
                heterogeneity_method: HeterogeneityMethod::REML,
                ..Default::default()
            });
            let u = az.analyze(&base_studies);
            let k_eff = if matches!(model, MetaAnalysisModel::RandomEffects) {
                u.k as f64 - 1.0
            } else {
                u.k as f64
            };
            for &c in &[1e-250_f64, 1e250_f64] {
                let scaled: Vec<Study> = base_studies
                    .iter()
                    .map(|s| Study {
                        effect_size: s.effect_size * c,
                        standard_error: s.standard_error * c,
                        ..s.clone()
                    })
                    .collect();
                let res = az.analyze(&scaled);
                assert!(res.heterogeneity.tau_squared.is_finite() || c > 1e150);
                assert!((res.heterogeneity.tau / c - u.heterogeneity.tau).abs() < 1e-11);
                assert!((res.pooled_effect / c - u.pooled_effect).abs() < 1e-11);
                assert!((res.pooled_se / c - u.pooled_se).abs() < 1e-11);
                for (sr_s, sr_u) in res.study_results.iter().zip(u.study_results.iter()) {
                    assert!((sr_s.weight_percent - sr_u.weight_percent).abs() < 1e-11);
                }
                if let (Some((pi_lo_s, pi_hi_s)), Some((pi_lo_u, pi_hi_u))) =
                    (res.prediction_interval, u.prediction_interval)
                {
                    assert!((pi_lo_s / c - pi_lo_u).abs() < 1e-11);
                    assert!((pi_hi_s / c - pi_hi_u).abs() < 1e-11);
                }
                let ll_u = u.model_fit.log_likelihood.unwrap();
                let ll_s = res.model_fit.log_likelihood.unwrap();
                assert!((ll_s - (ll_u - k_eff * c.ln())).abs() < 1e-9);
            }
        }
    }
}
