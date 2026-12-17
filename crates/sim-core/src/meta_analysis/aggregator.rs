//! Meta-analysis aggregator

use super::types::*;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Aggregates results across papers
#[derive(Debug, Clone)]
pub struct MetaAggregator {
    /// config.
    pub config: MetaAnalysisConfig,
    /// papers.
    pub papers: Vec<PaperResults>,
}

impl MetaAggregator {
    #[must_use]
    /// new.
    pub const fn new(config: MetaAnalysisConfig) -> Self {
        Self {
            config,
            papers: Vec::new(),
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Add paper results
    pub fn add_paper(&mut self, results: PaperResults) {
        self.papers.push(results);
    }

    fn smd_sampling_ses(&self, study_data: &[(f64, usize)]) -> Option<Vec<f64>> {
        if !study_data.iter().any(|(_, n)| *n > 0) {
            return None;
        }
        let fallback_n = self.config.min_sample_size.max(4) as f64;
        Some(
            study_data
                .iter()
                .map(|&(d, n)| {
                    let eff_n = if n > 0 { n as f64 } else { fallback_n };
                    // Hedges & Olkin (1985) SMD sampling SE = sqrt(4/N + d^2/(2N)) via overflow-safe hypot
                    (4.0 / eff_n).sqrt().hypot(d / (2.0 * eff_n).sqrt())
                })
                .collect(),
        )
    }

    fn unweighted_mean_and_sem(effects: &[f64]) -> (f64, f64) {
        let k = effects.len() as f64;
        let scale = effects.iter().map(|e| e.abs()).fold(0.0_f64, f64::max);
        if scale <= f64::MIN_POSITIVE || !scale.is_finite() {
            return (0.0, 0.0);
        }
        let norm_mean = effects.iter().map(|e| e / scale).sum::<f64>() / k;
        let mean = norm_mean * scale;
        let se = if k > 1.0 {
            let norm_var = effects
                .iter()
                .map(|e| ((e / scale) - norm_mean).powi(2))
                .sum::<f64>()
                / (k - 1.0);
            (norm_var / k).sqrt() * scale
        } else {
            0.0
        };
        (mean, se)
    }

    fn pooled_dl_statistics_from_ses(effects: &[f64], ses: &[f64]) -> (f64, f64, f64) {
        let mut pos_ses: Vec<f64> = ses
            .iter()
            .copied()
            .filter(|s| s.is_finite() && *s > 0.0)
            .collect();
        if pos_ses.is_empty() {
            let (mean, se) = Self::unweighted_mean_and_sem(effects);
            return (mean, se, 0.0);
        }
        pos_ses.sort_by(f64::total_cmp);
        let mid = pos_ses.len() / 2;
        let se_scale = if pos_ses.len() % 2 == 0 {
            0.5 * (pos_ses[mid - 1] + pos_ses[mid])
        } else {
            pos_ses[mid]
        }
        .max(f64::MIN_POSITIVE);

        let norm_vars: Vec<f64> = ses
            .iter()
            .map(|&se| {
                if se.is_finite() && se > 0.0 {
                    let r = se / se_scale;
                    if r.is_finite() {
                        (r * r).clamp(1e-12, 1e12)
                    } else {
                        1e12
                    }
                } else {
                    1.0
                }
            })
            .collect();
        let fe_weights: Vec<f64> = norm_vars.iter().map(|&v| 1.0 / v).collect();
        let sum_fe: f64 = fe_weights.iter().sum();
        let mean_fe = effects
            .iter()
            .zip(&fe_weights)
            .map(|(e, w)| e * w)
            .sum::<f64>()
            / sum_fe;

        if effects.len() < 2 {
            return (mean_fe, se_scale / sum_fe.sqrt(), 0.0);
        }

        let df = (effects.len() - 1) as f64;
        let q: f64 = effects
            .iter()
            .zip(&fe_weights)
            .map(|(e, w)| w * ((e - mean_fe) / se_scale).powi(2))
            .sum();
        let i_squared = if !q.is_finite() || q <= df || q <= 0.0 {
            0.0
        } else {
            ((q - df) / q).clamp(0.0, 1.0)
        };

        let sum_fe_sq: f64 = fe_weights.iter().map(|w| w * w).sum();
        let c_norm = sum_fe - sum_fe_sq / sum_fe;
        let tau_squared_norm = if q > df && c_norm > 1e-12 && q.is_finite() {
            (q - df) / c_norm
        } else {
            0.0
        };

        let re_weights: Vec<f64> = norm_vars
            .iter()
            .map(|&v| 1.0 / (v + tau_squared_norm))
            .collect();
        let sum_re: f64 = re_weights.iter().sum();
        let mean_re = effects
            .iter()
            .zip(&re_weights)
            .map(|(e, w)| e * w)
            .sum::<f64>()
            / sum_re;
        let std_error_re = se_scale / sum_re.sqrt();
        (mean_re, std_error_re, i_squared)
    }

    #[cfg(test)]
    fn pooled_dl_statistics(effects: &[f64], variances: &[f64]) -> (f64, f64, f64) {
        let ses: Vec<f64> = variances
            .iter()
            .map(|&v| {
                if v.is_finite() && v > 0.0 {
                    v.sqrt()
                } else {
                    0.0
                }
            })
            .collect();
        Self::pooled_dl_statistics_from_ses(effects, &ses)
    }

    /// Aggregate effect sizes across papers
    #[must_use]
    pub fn aggregate_effect_sizes(&self, metric: &str) -> Option<MetaEffectSize> {
        let study_data: Vec<(f64, usize)> = self
            .papers
            .iter()
            .filter_map(|p| {
                p.effect_sizes
                    .get(metric)
                    .copied()
                    .map(|e| (e, p.sample_size))
            })
            .filter(|(e, _)| e.is_finite())
            .collect();

        if study_data.is_empty() {
            return None;
        }

        let effects: Vec<f64> = study_data.iter().map(|(e, _)| *e).collect();

        let (mean, std_error, heterogeneity) = if let Some(ses) = self.smd_sampling_ses(&study_data)
        {
            Self::pooled_dl_statistics_from_ses(&effects, &ses)
        } else {
            let (unweighted_mean, unweighted_se) = Self::unweighted_mean_and_sem(&effects);
            (unweighted_mean, unweighted_se, 0.0)
        };

        Some(MetaEffectSize {
            metric: metric.to_string(),
            mean_effect: mean,
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            std_error,
            num_studies: effects.len(),
            heterogeneity,
        })
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Compare two papers
    #[must_use]
    pub fn compare_papers(&self, paper_a: &str, paper_b: &str) -> Option<CrossPaperComparison> {
        let a = self.papers.iter().find(|p| p.paper_id == paper_a)?;
        let b = self.papers.iter().find(|p| p.paper_id == paper_b)?;

        let mut common_metrics: Vec<String> = a
            .metrics
            .keys()
            .filter(|k| b.metrics.contains_key(*k))
            .cloned()
            .collect();

        if common_metrics.is_empty() {
            return None;
        }

        common_metrics.sort(); // SIM-004: deterministic order across platforms

        // Calculate correlation across common metrics
        let a_values: Vec<f64> = common_metrics
            .iter()
            .filter_map(|m| a.metrics.get(m).copied())
            .collect();
        let b_values: Vec<f64> = common_metrics
            .iter()
            .filter_map(|m| b.metrics.get(m).copied())
            .collect();
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001

        let correlation = Self::pearson_correlation(&a_values, &b_values).unwrap_or(0.0);

        let sign_of = |x: f64| -> i32 {
            if x > 0.0 {
                1
            } else if x < 0.0 {
                -1
            } else {
                0
            }
        };

        let common_effects: Vec<&String> = a
            .effect_sizes
            .keys()
            .filter(|k| b.effect_sizes.contains_key(*k))
            .collect();

        let agreements = common_effects
            .iter()
            .filter(|k| {
                let va = a.effect_sizes.get(**k).copied().unwrap_or(f64::NAN);
                let vb = b.effect_sizes.get(**k).copied().unwrap_or(f64::NAN);
                va.is_finite() && vb.is_finite() && sign_of(va) == sign_of(vb)
            })
            .count();
        let total_effects = common_effects.len();
        let agreement_score = if total_effects > 0 {
            agreements as f64 / total_effects as f64
        } else {
            0.0
        };

        Some(CrossPaperComparison {
            paper_a: paper_a.to_string(),
            paper_b: paper_b.to_string(),
            comparable_metrics: common_metrics,
            correlation,
            agreement_score,
        })
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Pearson correlation
    fn pearson_correlation(x: &[f64], y: &[f64]) -> Option<f64> {
        crate::stats::pearson_r_f64(x, y)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Identify cross-cutting themes
    #[must_use]
    pub fn identify_themes(&self) -> Vec<CrossCuttingTheme> {
        let mut themes = Vec::new();

        // Theme: Trust emergence
        let trust_papers: Vec<String> = self
            .papers
            .iter()
            .filter(|p| p.metrics.contains_key("trust_emergence"))
            .map(|p| p.paper_name.clone())
            .collect();

        if trust_papers.len() >= 2 {
            themes.push(CrossCuttingTheme {
                theme_name: "Trust Emergence".to_string(),
                description: "How trust emerges in social systems".to_string(),
                papers: trust_papers,
                strength: 0.8,
            });
        }

        // Theme: Cooperation dynamics
        let coop_papers: Vec<String> = self
            .papers
            .iter()
            .filter(|p| p.metrics.contains_key("cooperation_rate"))
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            .map(|p| p.paper_name.clone())
            .collect();

        if coop_papers.len() >= 2 {
            themes.push(CrossCuttingTheme {
                theme_name: "Cooperation Dynamics".to_string(),
                description: "Patterns of cooperation and defection".to_string(),
                papers: coop_papers,
                strength: 0.75,
            });
        }

        // Theme: Network effects
        let network_papers: Vec<String> = self
            .papers
            .iter()
            .filter(|p| p.metrics.contains_key("network_clustering"))
            .map(|p| p.paper_name.clone())
            .collect();

        if network_papers.len() >= 2 {
            themes.push(CrossCuttingTheme {
                theme_name: "Network Structure Effects".to_string(),
                description: "Impact of network topology on outcomes".to_string(),
                papers: network_papers,
                strength: 0.7,
            });
        }

        themes
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Identify research gaps
    #[must_use]
    pub fn identify_gaps(&self) -> Vec<ResearchGap> {
        let mut gaps = Vec::new();

        // Check for missing replications
        let unreplicated: Vec<String> = self
            .papers
            .iter()
            .filter(|p| p.p_values.len() < 2)
            .map(|p| p.paper_id.clone())
            .collect();

        if !unreplicated.is_empty() {
            gaps.push(ResearchGap {
                gap_description: "Limited replication studies".to_string(),
                affected_papers: unreplicated,
                severity: GapSeverity::Medium,
                suggested_research: "Conduct systematic replication experiments".to_string(),
            });
        }

        // Check for small sample sizes
        let small_sample: Vec<String> = self
            .papers
            .iter()
            .filter(|p| p.sample_size < self.config.min_sample_size)
            .map(|p| p.paper_id.clone())
            .collect();

        // TAG: surface=simulation owner=research-team rule=SIM-001
        if !small_sample.is_empty() {
            gaps.push(ResearchGap {
                gap_description: "Insufficient statistical power".to_string(),
                affected_papers: small_sample,
                severity: GapSeverity::High,
                suggested_research: "Increase sample sizes for more reliable estimates".to_string(),
            });
        }

        gaps
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Assess publication readiness
    #[must_use]
    pub fn assess_publication_readiness(&self, paper_id: &str) -> Option<PublicationReadiness> {
        let paper = self.papers.iter().find(|p| p.paper_id == paper_id)?;

        let replication_score = if paper.p_values.len() >= 2 { 0.9 } else { 0.5 };
        let novelty_score = if paper.effect_sizes.len() >= 3 {
            0.8
        } else {
            0.6
        };
        let rigor_score = if paper.sample_size >= self.config.min_sample_size {
            0.85
        } else {
            0.6
        };

        let overall = (replication_score + novelty_score + rigor_score) / 3.0;

        let mut recommendations = Vec::new();
        if replication_score < 0.8 {
            recommendations.push("Increase replication runs".to_string());
        }
        if rigor_score < 0.8 {
            recommendations.push("Increase sample size".to_string());
        }

        Some(PublicationReadiness {
            paper_id: paper_id.to_string(),
            replication_score,
            novelty_score,
            rigor_score,
            overall_readiness: overall,
            recommendations,
        })
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate comprehensive report
    #[must_use]
    pub fn generate_report(&self) -> MetaAnalysisReport {
        let themes = self.identify_themes();
        let gaps = self.identify_gaps();

        let readiness: Vec<PublicationReadiness> = self
            .papers
            .iter()
            .filter_map(|p| self.assess_publication_readiness(&p.paper_id))
            .collect();

        MetaAnalysisReport {
            num_papers: self.papers.len(),
            themes,
            gaps,
            publication_readiness: readiness,
            overall_quality: self.calculate_overall_quality(),
        }
    }

    fn calculate_overall_quality(&self) -> f64 {
        if self.papers.is_empty() {
            return 0.0;
        }

        let sample_scores: f64 = self
            .papers
            .iter()
            .map(|p| (p.sample_size as f64 / 100.0).min(1.0))
            .sum();

        sample_scores / self.papers.len() as f64
    }
}

impl Default for MetaAggregator {
    fn default() -> Self {
        Self::new(MetaAnalysisConfig::default())
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Meta-analyzed effect size
#[derive(Debug, Clone)]
pub struct MetaEffectSize {
    /// metric.
    pub metric: String,
    /// mean effect.
    pub mean_effect: f64,
    /// std error.
    pub std_error: f64,
    /// num studies.
    pub num_studies: usize,
    /// heterogeneity.
    pub heterogeneity: f64,
}

/// Comprehensive meta-analysis report
#[derive(Debug, Clone)]
pub struct MetaAnalysisReport {
    /// num papers.
    pub num_papers: usize,
    /// themes.
    pub themes: Vec<CrossCuttingTheme>,
    /// gaps.
    pub gaps: Vec<ResearchGap>,
    /// publication readiness.
    pub publication_readiness: Vec<PublicationReadiness>,
    /// overall quality.
    // TAG: surface=simulation owner=platform-team rule=GENERAL-001
    pub overall_quality: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn create_test_paper(id: &str, sample_size: usize) -> PaperResults {
        let mut metrics = HashMap::new();
        metrics.insert("trust_emergence".to_string(), 0.75);

        let mut effect_sizes = HashMap::new();
        effect_sizes.insert("main_effect".to_string(), 0.5);

        PaperResults {
            paper_id: id.to_string(),
            paper_name: format!("Paper {id}"),
            metrics,
            effect_sizes,
            p_values: HashMap::new(),
            sample_size,
            confidence_level: 0.95,
        }
    }

    #[test]
    fn test_add_and_aggregate() {
        let mut aggregator = MetaAggregator::default();

        aggregator.add_paper(create_test_paper("A", 100));
        aggregator.add_paper(create_test_paper("B", 150));

        // TAG: surface=simulation owner=research-team rule=SIM-001
        assert_eq!(aggregator.papers.len(), 2);
    }

    #[test]
    fn test_compare_papers() {
        let mut aggregator = MetaAggregator::default();

        aggregator.add_paper(create_test_paper("A", 100));
        aggregator.add_paper(create_test_paper("B", 100));

        let comparison = aggregator.compare_papers("A", "B");
        assert!(comparison.is_some());
    }

    #[test]
    fn test_identify_themes() {
        let mut aggregator = MetaAggregator::default();

        let mut paper = create_test_paper("A", 100);
        paper.metrics.insert("trust_emergence".to_string(), 0.8);
        aggregator.add_paper(paper);

        let mut paper2 = create_test_paper("B", 100);
        paper2.metrics.insert("trust_emergence".to_string(), 0.7);
        aggregator.add_paper(paper2);

        let themes = aggregator.identify_themes();
        assert!(!themes.is_empty());
    }

    #[test]
    fn test_identify_gaps() {
        let mut aggregator = MetaAggregator::default();
        aggregator.add_paper(create_test_paper("A", 20)); // Small sample

        let gaps = aggregator.identify_gaps();
        assert!(!gaps.is_empty());
    }

    #[test]
    fn test_aggregate_effect_sizes_zero_sample_sizes_uses_empirical_sem() {
        let mut aggregator = MetaAggregator::default();
        for (idx, eff) in [0.2_f64, 0.4, 0.6].iter().enumerate() {
            let mut paper = create_test_paper(&format!("Z{idx}"), 0);
            paper.effect_sizes.insert("main_effect".to_string(), *eff);
            aggregator.add_paper(paper);
        }
        let res = aggregator.aggregate_effect_sizes("main_effect").unwrap();
        assert!((res.mean_effect - 0.4).abs() < 1e-12);
        // Sample variance = ((0.2^2 + 0 + 0.2^2) / 2) = 0.04; SEM = sqrt(0.04 / 3)
        let expected_sem = (0.04_f64 / 3.0).sqrt();
        assert!(
            (res.std_error - expected_sem).abs() < 1e-12,
            "expected empirical SEM {expected_sem}, got {}",
            res.std_error
        );
        assert_eq!(res.heterogeneity, 0.0);
    }

    #[test]
    fn test_aggregate_effect_sizes_dl_random_effects_monte_carlo_coverage() {
        fn splitmix64(state: &mut u64) -> f64 {
            *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = *state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            ((z >> 11) as f64) / ((1u64 << 53) as f64)
        }
        fn std_normal(state: &mut u64) -> f64 {
            let u1 = splitmix64(state).max(1e-15);
            let u2 = splitmix64(state);
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        }

        let mut rng = 0xDEAD_BEEF_CAFE_2026_u64;
        let true_mu = 0.5_f64;
        let true_tau = 0.5_f64; // tau^2 = 0.25
        let trials = 2_000usize;
        let study_ns = [
            80usize, 100, 120, 140, 160, 180, 200, 220, 240, 280, 320, 400,
        ];
        let mut covered = 0usize;

        for _ in 0..trials {
            let mut agg = MetaAggregator::default();
            for (idx, &n) in study_ns.iter().enumerate() {
                let eff_true = true_mu + true_tau * std_normal(&mut rng);
                let v_i = 4.0 / (n as f64) + (eff_true * eff_true) / (2.0 * (n as f64));
                let obs = eff_true + v_i.sqrt() * std_normal(&mut rng);
                let mut paper = create_test_paper(&format!("S{idx}"), n);
                paper.effect_sizes.insert("tau_test".to_string(), obs);
                agg.add_paper(paper);
            }
            let pooled = agg.aggregate_effect_sizes("tau_test").unwrap();
            let lo = pooled.mean_effect - 1.96 * pooled.std_error;
            let hi = pooled.mean_effect + 1.96 * pooled.std_error;
            if (lo..=hi).contains(&true_mu) {
                covered += 1;
            }
        }
        let coverage = (covered as f64) / (trials as f64);
        assert!(
            (0.90..=0.98).contains(&coverage),
            "DL random-effects 95% CI coverage out of nominal range: {coverage:.4}"
        );
    }

    #[test]
    fn test_pooled_dl_equilibration_and_micro_scale_compare_papers() {
        let effects = [0.2_f64, 0.5, 0.8];
        let unit_vars = [0.04_f64, 0.09, 0.05];
        let micro_eff: Vec<f64> = effects.iter().map(|e| e * 1e-9).collect();
        let macro_eff: Vec<f64> = effects.iter().map(|e| e * 1e9).collect();
        let micro_vars: Vec<f64> = unit_vars.iter().map(|v| v * 1e-18).collect();
        let macro_vars: Vec<f64> = unit_vars.iter().map(|v| v * 1e18).collect();

        let (m_unit, se_unit, i2_unit) = MetaAggregator::pooled_dl_statistics(&effects, &unit_vars);
        let (m_micro, se_micro, i2_micro) =
            MetaAggregator::pooled_dl_statistics(&micro_eff, &micro_vars);
        let (m_macro, se_macro, i2_macro) =
            MetaAggregator::pooled_dl_statistics(&macro_eff, &macro_vars);

        assert!((m_micro / 1e-9 - m_unit).abs() < 1e-12);
        assert!((m_macro / 1e9 - m_unit).abs() < 1e-12);
        assert!((i2_unit - i2_micro).abs() < 1e-12);
        assert!((i2_unit - i2_macro).abs() < 1e-12);
        assert!((se_micro / 1e-9 - se_unit).abs() < 1e-12);
        assert!((se_macro / 1e9 - se_unit).abs() < 1e-12);

        let mut agg = MetaAggregator::default();
        let mut p1 = create_test_paper("P1", 100);
        p1.effect_sizes.clear();
        p1.effect_sizes.insert("e".to_string(), 1e-15);
        let mut p2 = create_test_paper("P2", 100);
        p2.effect_sizes.clear();
        p2.effect_sizes.insert("e".to_string(), -1e-15);
        agg.add_paper(p1);
        agg.add_paper(p2);
        let cmp = agg.compare_papers("P1", "P2").unwrap();
        assert_eq!(cmp.agreement_score, 0.0);
    }

    #[test]
    fn test_aggregate_effect_sizes_macro_micro_scale_invariant_without_overflow() {
        for scale in [1e-250_f64, 1.0, 1e250] {
            let mut agg = MetaAggregator::default();
            for (idx, val) in [1.0_f64, 2.0, 3.0].iter().enumerate() {
                let mut paper = create_test_paper(&format!("M{idx}"), 100);
                paper.effect_sizes.insert("m".to_string(), val * scale);
                agg.add_paper(paper);
            }
            let res = agg.aggregate_effect_sizes("m").unwrap();
            assert!(
                res.mean_effect.is_finite(),
                "mean must be finite at {scale:e}"
            );
            assert!(
                res.std_error.is_finite() && res.std_error > 0.0,
                "std_error must be positive finite at {scale:e}, got {}",
                res.std_error
            );
            assert!((res.mean_effect / scale - 2.0).abs() < 0.25);
        }
    }
}
