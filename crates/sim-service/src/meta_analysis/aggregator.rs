//! Cross-Paper Meta-Analysis Aggregator (P1-SIM-5)
//!
//! Aggregates results across all 12 research papers.

use std::collections::HashMap;

use super::types::*;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Aggregates results from multiple papers
#[derive(Debug)]
pub struct MetaAggregator;

impl MetaAggregator {
    /// Create new aggregator
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Aggregate results across all 12 papers from empirical `ResultStore` records.
    /// When no empirical runs exist for a paper, reports `ExperimentStatus::Pending`
    /// with zero sample size and zero completed coverage (no synthetic fabrication).
    #[must_use]
    pub fn aggregate_from_results(
        &self,
        stored_results: &[crate::persistence::result_store::StoredResult],
    ) -> CrossPaperAnalysis {
        let papers = ResearchPaper::all();
        let mut paper_results = HashMap::new();

        for paper in &papers {
            let results = self.aggregate_paper_from_results(*paper, stored_results);
            paper_results.insert(*paper, results);
        }

        let themes = self.identify_cross_cutting_themes(&paper_results);
        let synthesis = self.generate_synthesis(&paper_results, &themes);

        CrossPaperAnalysis {
            papers: paper_results,
            cross_cutting_themes: themes,
            overall_synthesis: synthesis,
            generated_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// Aggregate results from all papers (honest empty-store baseline: no synthetic completions)
    #[must_use]
    pub fn aggregate_all(&self) -> CrossPaperAnalysis {
        self.aggregate_from_results(&[])
    }

    fn matches_paper(
        paper: ResearchPaper,
        res: &crate::persistence::result_store::StoredResult,
    ) -> bool {
        let code = paper.short_code().to_ascii_lowercase();
        let exp_lower = res.experiment_id.to_ascii_lowercase();
        let name_lower = res.experiment_name.to_ascii_lowercase();
        exp_lower.starts_with(&code)
            || exp_lower.contains(&format!("-{code}-"))
            || name_lower.contains(&code)
            || res
                .tags
                .iter()
                .any(|t| t.eq_ignore_ascii_case(paper.short_code()))
    }

    fn extract_metric_value(metrics: &serde_json::Value) -> f64 {
        for key in [
            "primary_outcome",
            "effect_size",
            "r_squared",
            "auc",
            "trust_improvement",
            "lambda",
            "heritability",
            "sigma",
        ] {
            if let Some(v) = metrics.get(key).and_then(serde_json::Value::as_f64) {
                if v.is_finite() {
                    return v;
                }
            }
        }
        0.0
    }

    fn extract_sample_size(res: &crate::persistence::result_store::StoredResult) -> usize {
        res.metrics
            .get("sample_size")
            .or_else(|| res.config.get("agent_count"))
            .and_then(serde_json::Value::as_u64)
            .map_or(0, |n| n as usize)
    }

    fn stored_to_experiment_summary(
        r: &crate::persistence::result_store::StoredResult,
    ) -> ExperimentSummary {
        use crate::persistence::result_store::ResultStatus;
        let status = match r.status {
            ResultStatus::Completed => ExperimentStatus::Completed,
            ResultStatus::Running => ExperimentStatus::Running,
            ResultStatus::Failed | ResultStatus::Cancelled => ExperimentStatus::Failed,
        };
        let mut key_metrics = HashMap::new();
        if let Some(obj) = r.metrics.as_object() {
            for (k, v) in obj {
                if let Some(num) = v.as_f64().filter(|x| x.is_finite()) {
                    key_metrics.insert(k.clone(), num);
                }
            }
        }
        let primary = Self::extract_metric_value(&r.metrics);
        let ci_raw_lo = r
            .metrics
            .get("ci_lower")
            .and_then(serde_json::Value::as_f64)
            .filter(|x| x.is_finite())
            .unwrap_or(primary);
        let ci_raw_hi = r
            .metrics
            .get("ci_upper")
            .and_then(serde_json::Value::as_f64)
            .filter(|x| x.is_finite())
            .unwrap_or(primary);
        let (ci_lo, ci_hi) = (ci_raw_lo.min(ci_raw_hi), ci_raw_lo.max(ci_raw_hi));
        ExperimentSummary {
            id: r.experiment_id.clone(),
            name: r.experiment_name.clone(),
            status,
            sample_size: Self::extract_sample_size(r),
            key_metrics,
            primary_outcome: primary,
            confidence_interval: (ci_lo, ci_hi),
        }
    }

    /// Aggregate empirical results for a single paper from stored runs.
    #[must_use]
    pub fn aggregate_paper_from_results(
        &self,
        paper: ResearchPaper,
        stored_results: &[crate::persistence::result_store::StoredResult],
    ) -> PaperResults {
        let matching: Vec<_> = stored_results
            .iter()
            .filter(|r| !r.is_deleted && Self::matches_paper(paper, r))
            .collect();

        let experiments: Vec<ExperimentSummary> = if matching.is_empty() {
            vec![ExperimentSummary {
                id: format!("{}-P0-1", paper.short_code()),
                name: format!("{} Primary Experiment", paper.name()),
                status: ExperimentStatus::Pending,
                sample_size: 0,
                key_metrics: HashMap::new(),
                primary_outcome: 0.0,
                confidence_interval: (0.0, 0.0),
            }]
        } else {
            matching
                .iter()
                .map(|r| Self::stored_to_experiment_summary(r))
                .collect()
        };

        let completed: Vec<&ExperimentSummary> = experiments
            .iter()
            .filter(|e| matches!(e.status, ExperimentStatus::Completed))
            .collect();

        let effect_sizes: Vec<EffectSizeMetric> = completed
            .iter()
            .filter(|e| e.sample_size > 0)
            .map(|e| EffectSizeMetric {
                metric_name: e.name.clone(),
                value: e.primary_outcome,
                confidence_interval: e.confidence_interval,
                interpretation: if e.primary_outcome.abs() >= 0.8 {
                    "Large effect".to_string()
                } else if e.primary_outcome.abs() >= 0.5 {
                    "Medium effect".to_string()
                } else if e.primary_outcome.abs() >= 0.2 {
                    "Small effect".to_string()
                } else {
                    "Negligible effect".to_string()
                },
            })
            .collect();

        let key_findings: Vec<KeyFinding> = if completed.is_empty() {
            Vec::new()
        } else {
            vec![KeyFinding {
                claim: format!(
                    "{} empirical runs completed for {}",
                    completed.len(),
                    paper.name()
                ),
                evidence_strength: if completed.len() >= 3 {
                    EvidenceStrength::Strong
                } else if completed.len() == 2 {
                    EvidenceStrength::Moderate
                } else {
                    EvidenceStrength::Weak
                },
                replication_status: if completed.len() >= 2 {
                    ReplicationStatus::Replicated
                } else {
                    ReplicationStatus::PendingReplication
                },
                supporting_experiments: completed.iter().map(|e| e.id.clone()).collect(),
            }]
        };

        let completed_count = completed.len();
        let coverage = self.calculate_coverage(paper, &experiments);

        PaperResults {
            paper,
            experiments,
            key_findings,
            effect_sizes,
            validation_status: ValidationStatus {
                pre_registered: matches!(paper, ResearchPaper::Gtt | ResearchPaper::Docas),
                osf_link: None,
                replication_attempts: matching.len(),
                successful_replications: completed_count,
            },
            coverage_percentage: coverage,
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Aggregate results for a single paper (empty-store honest baseline)
    #[must_use]
    pub fn aggregate_paper(&self, paper: ResearchPaper) -> PaperResults {
        self.aggregate_paper_from_results(paper, &[])
    }

    /// Calculate coverage percentage
    fn calculate_coverage(&self, _paper: ResearchPaper, experiments: &[ExperimentSummary]) -> f32 {
        if experiments.is_empty() {
            return 0.0;
        }
        let completed = experiments
            .iter()
            .filter(|e| matches!(e.status, ExperimentStatus::Completed))
            .count() as f32;
        completed / experiments.len() as f32 * 100.0
    }

    /// Identify cross-cutting themes solely from completed empirical runs
    fn identify_cross_cutting_themes(
        &self,
        papers: &HashMap<ResearchPaper, PaperResults>,
    ) -> Vec<CrossCuttingTheme> {
        let completed_papers: Vec<ResearchPaper> = ResearchPaper::all()
            .into_iter()
            .filter(|p| {
                papers
                    .get(p)
                    .is_some_and(|r| r.validation_status.successful_replications > 0)
            })
            .collect();
        if completed_papers.len() < 2 {
            return Vec::new();
        }
        let evidence: Vec<String> = completed_papers
            .iter()
            .filter_map(|p| {
                papers.get(p).map(|r| {
                    format!(
                        "{}: {} completed run(s)",
                        p.short_code(),
                        r.validation_status.successful_replications
                    )
                })
            })
            .collect();
        vec![CrossCuttingTheme {
            theme: "Empirical Cross-Paper Trust Convergence".to_string(),
            description: "Observed convergence across completed simulation experiment runs"
                .to_string(),
            affected_papers: completed_papers.clone(),
            consistency_score: (completed_papers.len() as f32 / ResearchPaper::all().len() as f32)
                .clamp(0.0, 1.0),
            supporting_evidence: evidence,
        }]
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate synthesis report using `validation::meta::MetaAnalyzer`
    fn generate_synthesis(
        &self,
        papers: &HashMap<ResearchPaper, PaperResults>,
        themes: &[CrossCuttingTheme],
    ) -> SynthesisReport {
        use crate::validation::meta::{MetaAnalysisConfig, MetaAnalyzer, Study, StudySource};

        let total_experiments: usize = papers.values().map(|p| p.experiments.len()).sum();
        let completed_experiments: usize = papers
            .values()
            .flat_map(|p| &p.experiments)
            .filter(|e| matches!(e.status, ExperimentStatus::Completed))
            .count();

        let mut studies = Vec::new();
        let all_papers = ResearchPaper::all();
        for paper in &all_papers {
            if let Some(res) = papers.get(paper) {
                for exp in &res.experiments {
                    if !matches!(exp.status, ExperimentStatus::Completed) || exp.sample_size == 0 {
                        continue;
                    }
                    let ci_width = ((exp.confidence_interval.1 / 3.92)
                        - (exp.confidence_interval.0 / 3.92))
                        .abs();
                    let se = if ci_width > 0.0 && ci_width.is_finite() {
                        ci_width
                    } else {
                        (4.0 / exp.sample_size as f64).sqrt()
                    };
                    if se.is_finite() && se > 0.0 && exp.primary_outcome.is_finite() {
                        let mut metadata = HashMap::new();
                        metadata.insert("paper".to_string(), paper.short_code().to_string());
                        studies.push(Study {
                            id: exp.id.clone(),
                            name: exp.name.clone(),
                            effect_size: exp.primary_outcome,
                            standard_error: se,
                            sample_size: exp.sample_size,
                            confidence_interval: Some(exp.confidence_interval),
                            year: None,
                            source: StudySource::Simulation,
                            metadata,
                        });
                    }
                }
            }
        }

        let analyzer = MetaAnalyzer::new(MetaAnalysisConfig::default());
        let meta = analyzer.analyze(&studies);

        SynthesisReport {
            total_experiments,
            completed_experiments,
            // TAG: surface=simulation owner=research-team rule=SIM-001
            overall_effect_size: meta.pooled_effect,
            heterogeneity: HeterogeneityMetrics {
                i_squared: meta.heterogeneity.i_squared / 100.0,
                tau_squared: meta.heterogeneity.tau_squared,
                q_statistic: meta.heterogeneity.q,
                p_value: meta.heterogeneity.q_pvalue,
            },
            research_gaps: self.identify_gaps(papers, themes),
            recommendations: if completed_experiments == 0 {
                vec![
                    "No completed empirical runs stored yet; execute batch/experiment runs to populate cross-paper synthesis."
                        .to_string(),
                ]
            } else {
                vec![
                    "Increase sample sizes for pending experiments".to_string(),
                    "Standardize replication protocols across papers".to_string(),
                ]
            },
        }
    }

    /// Identify research gaps
    fn identify_gaps(
        &self,
        papers: &HashMap<ResearchPaper, PaperResults>,
        _themes: &[CrossCuttingTheme],
    ) -> Vec<ResearchGap> {
        let mut gaps = Vec::new();
        let all_papers = ResearchPaper::all();

        // Check for papers with low coverage in deterministic order
        for paper in &all_papers {
            if let Some(results) = papers.get(paper) {
                if results.coverage_percentage < 50.0 {
                    // TAG: surface=simulation owner=platform-team rule=GENERAL-001
                    gaps.push(ResearchGap {
                        area: format!("{} Coverage", paper.name()),
                        description: format!(
                            "Only {:.0}% of experiments completed",
                            results.coverage_percentage
                        ),
                        priority: GapPriority::High,
                        affected_papers: vec![*paper],
                    });
                }
            }
        }

        // Check for lack of replication in deterministic order
        for paper in &all_papers {
            if let Some(results) = papers.get(paper) {
                if results.validation_status.successful_replications < 2 {
                    gaps.push(ResearchGap {
                        area: format!("{} Replication", paper.name()),
                        description: "Insufficient successful replications".to_string(),
                        priority: GapPriority::Critical,
                        affected_papers: vec![*paper],
                    });
                }
            }
        }

        gaps
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Compare two papers from empirical results (zero-baseline when unpopulated)
    #[must_use]
    pub fn compare_papers_from_results(
        &self,
        paper1: ResearchPaper,
        paper2: ResearchPaper,
        stored_results: &[crate::persistence::result_store::StoredResult],
    ) -> PaperComparison {
        let p1 = self.aggregate_paper_from_results(paper1, stored_results);
        let p2 = self.aggregate_paper_from_results(paper2, stored_results);
        let n1: usize = p1.experiments.iter().map(|e| e.sample_size).sum();
        let n2: usize = p2.experiments.iter().map(|e| e.sample_size).sum();
        let e1 = p1.effect_sizes.first().map_or(0.0, |e| e.value);
        let e2 = p2.effect_sizes.first().map_or(0.0, |e| e.value);

        let correlations = vec![
            MetricCorrelation {
                metric: "Sample Size".to_string(),
                paper1_value: n1 as f64,
                paper2_value: n2 as f64,
                difference: (n1 as f64 - n2 as f64).abs(),
                agreement: n1 > 0 && n2 > 0,
            },
            MetricCorrelation {
                metric: "Effect Size".to_string(),
                paper1_value: e1,
                paper2_value: e2,
                difference: (e1 - e2).abs(),
                agreement: !p1.effect_sizes.is_empty()
                    && !p2.effect_sizes.is_empty()
                    && (e1 - e2).abs() < 0.1,
            },
        ];

        PaperComparison {
            paper1,
            paper2,
            correlations,
            common_themes: if p1.validation_status.successful_replications > 0
                && p2.validation_status.successful_replications > 0
            {
                vec!["Empirical Replication".to_string()]
            } else {
                Vec::new()
            },
            divergent_findings: Vec::new(),
        }
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
    }

    /// Compare two papers (empty-store baseline)
    #[must_use]
    pub fn compare_papers(&self, paper1: ResearchPaper, paper2: ResearchPaper) -> PaperComparison {
        self.compare_papers_from_results(paper1, paper2, &[])
    }

    /// Assess publication readiness from stored empirical results
    #[must_use]
    pub fn assess_publication_readiness_from_results(
        &self,
        paper: ResearchPaper,
        stored_results: &[crate::persistence::result_store::StoredResult],
    ) -> PublicationReadiness {
        let results = self.aggregate_paper_from_results(paper, stored_results);

        let criteria = vec![
            ReadinessCriterion {
                name: "Experiment Coverage".to_string(),
                satisfied: results.coverage_percentage >= 80.0,
                score: results.coverage_percentage,
                notes: format!(
                    "{:.0}% of experiments completed",
                    results.coverage_percentage
                ),
            },
            ReadinessCriterion {
                name: "Replication Status".to_string(),
                satisfied: results.validation_status.successful_replications >= 2,
                score: ((results.validation_status.successful_replications as f32 / 3.0) * 100.0)
                    .min(100.0),
                notes: format!(
                    "{} successful replications",
                    results.validation_status.successful_replications
                ),
            },
            ReadinessCriterion {
                name: "Pre-registration".to_string(),
                satisfied: results.validation_status.pre_registered,
                score: if results.validation_status.pre_registered {
                    // TAG: surface=simulation owner=research-team rule=SIM-001
                    100.0
                } else {
                    0.0
                },
                notes: if results.validation_status.pre_registered {
                    "Pre-registered".to_string()
                } else {
                    "Not pre-registered".to_string()
                },
            },
            ReadinessCriterion {
                name: "Effect Size Evidence".to_string(),
                satisfied: !results.effect_sizes.is_empty(),
                score: if results.effect_sizes.is_empty() {
                    0.0
                } else {
                    90.0
                },
                notes: format!("{} effect sizes reported", results.effect_sizes.len()),
            },
        ];

        let overall_score = criteria.iter().map(|c| c.score).sum::<f32>() / criteria.len() as f32;

        let blockers: Vec<String> = criteria
            .iter()
            .filter(|c| !c.satisfied && c.name == "Experiment Coverage")
            .map(|c| format!("{}: {}", c.name, c.notes))
            .collect();

        PublicationReadiness {
            paper,
            overall_score,
            criteria,
            blockers,
            recommendations: vec![
                "Complete remaining experiments".to_string(),
                "Conduct additional replications".to_string(),
            ],
        }
    }

    /// Assess publication readiness (empty-store baseline)
    #[must_use]
    pub fn assess_publication_readiness(&self, paper: ResearchPaper) -> PublicationReadiness {
        self.assess_publication_readiness_from_results(paper, &[])
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for MetaAggregator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aggregate_all_empty_store_honest_pending() {
        let aggregator = MetaAggregator::new();
        let analysis = aggregator.aggregate_all();

        assert_eq!(analysis.papers.len(), 12);
        assert_eq!(analysis.overall_synthesis.total_experiments, 12);
        assert_eq!(analysis.overall_synthesis.completed_experiments, 0);
        assert!(analysis.cross_cutting_themes.is_empty());
        assert!(analysis
            .papers
            .values()
            .all(|p| p.coverage_percentage == 0.0 && p.effect_sizes.is_empty()));
    }

    #[test]
    fn test_aggregate_from_stored_results_computes_real_meta() {
        use crate::persistence::result_store::{ResultStatus, StoredResult};

        let aggregator = MetaAggregator::new();
        let stored = vec![
            StoredResult {
                id: "r1".to_string(),
                experiment_id: "GTT-P0-1".to_string(),
                experiment_name: "Lambda Universality".to_string(),
                run_id: "run-1".to_string(),
                status: ResultStatus::Completed,
                version: 1,
                config: serde_json::json!({"agent_count": 200}),
                metrics: serde_json::json!({"primary_outcome": 0.60, "ci_lower": 0.55, "ci_upper": 0.65}),
                artifacts: vec![],
                figures: vec![],
                created_at: "2026-12-13T00:00:00Z".to_string(),
                created_by: "test".to_string(),
                duration_secs: 1.0,
                tags: vec!["GTT".to_string()],
                description: None,
                is_deleted: false,
            },
            StoredResult {
                id: "r2".to_string(),
                experiment_id: "DOCAS-P0-1".to_string(),
                experiment_name: "DOCAS Sigma".to_string(),
                run_id: "run-2".to_string(),
                status: ResultStatus::Completed,
                version: 1,
                config: serde_json::json!({"agent_count": 200}),
                metrics: serde_json::json!({"primary_outcome": 0.70, "ci_lower": 0.65, "ci_upper": 0.75}),
                artifacts: vec![],
                figures: vec![],
                created_at: "2026-12-13T00:00:00Z".to_string(),
                created_by: "test".to_string(),
                duration_secs: 1.0,
                tags: vec!["DOCAS".to_string()],
                description: None,
                is_deleted: false,
            },
        ];
        let analysis = aggregator.aggregate_from_results(&stored);
        assert_eq!(analysis.overall_synthesis.completed_experiments, 2);
        assert!(analysis.overall_synthesis.overall_effect_size > 0.60);
        assert!(!analysis.cross_cutting_themes.is_empty());
    }

    #[test]
    fn test_compare_papers() {
        let aggregator = MetaAggregator::new();
        let comparison = aggregator.compare_papers(ResearchPaper::Gtt, ResearchPaper::Docas);

        assert_eq!(comparison.paper1, ResearchPaper::Gtt);
        assert_eq!(comparison.paper2, ResearchPaper::Docas);
        assert_eq!(comparison.correlations[0].paper1_value, 0.0);
        assert!(!comparison.correlations[0].agreement);
    }

    #[test]
    fn test_publication_readiness() {
        let aggregator = MetaAggregator::new();
        let readiness = aggregator.assess_publication_readiness(ResearchPaper::Gtt);

        assert_eq!(readiness.paper, ResearchPaper::Gtt);
        assert!(readiness.overall_score >= 0.0 && readiness.overall_score <= 100.0);
        assert!(!readiness.criteria.is_empty());
        assert!(!readiness.blockers.is_empty());
    }
}
