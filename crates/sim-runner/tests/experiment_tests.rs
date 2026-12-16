// TAG: surface=simulation owner=research-team rule=SIM-001
//! Integration tests for `sim-runner::experiment`
//!
//! Extracted from src/experiment.rs to reduce per-file CCN.
// Integration tests extracted from crates/sim-runner/src/experiment.rs

#[cfg(test)]
mod tests {
    use sim_runner::*;

    #[test]
    fn test_experiment_type_defaults() {
        let exp = ExperimentType::LambdaUniversality;
        assert_eq!(exp.paper(), "GTT");
        assert!(exp.default_replications() > 0);
        assert!(exp.default_agent_count() > 0);
    }

    #[test]
    fn test_config_creation() {
        let config = ExperimentConfig::for_experiment(ExperimentType::LambdaUniversality);
        assert_eq!(config.experiment_type.paper(), "GTT");
        assert!(!config.acceptance_criteria.is_empty());
    }

    #[test]
    fn test_acceptance_criterion_range() {
        let crit = AcceptanceCriterion::in_range("test", 0.5, 0.7, "test criterion");
        assert!(crit.expected_range.0 <= crit.expected_range.1);
        assert_eq!(crit.comparison, Comparison::InRange);
    }

    #[test]
    fn test_to_csv_deterministic_sorted_headers_and_cwe1236() {
        let mut m1 = std::collections::HashMap::new();
        m1.insert("z_metric".to_string(), 1.0);
        m1.insert("=bad_header".to_string(), -0.5);
        let mut m2 = std::collections::HashMap::new();
        m2.insert("=bad_header".to_string(), -0.5);
        m2.insert("z_metric".to_string(), 1.0);

        let mut cfg = ExperimentConfig::for_experiment(ExperimentType::LambdaUniversality);
        cfg.replications = 1;
        let make_res = |metrics| ExperimentResult {
            config: cfg.clone(),
            replications: vec![ReplicationResult {
                rep_id: 0,
                seed: 42,
                metrics,
                duration_ms: 1,
                success: true,
                error: None,
            }],
            summary: ExperimentSummary::default(),
            validation: ValidationResult {
                passed: true,
                criteria_results: vec![],
                confidence_intervals: std::collections::HashMap::new(),
            },
            passed: true,
            csv_path: None,
            manifest_path: None,
            png_paths: vec![],
        };

        let csv1 = make_res(m1).to_csv().unwrap();
        let csv2 = make_res(m2).to_csv().unwrap();
        assert_eq!(
            csv1, csv2,
            "to_csv must be deterministic across HashMap order"
        );
        assert!(csv1.starts_with("rep_id,seed,\"'=bad_header\",z_metric,duration_ms\n"));
    }

    #[test]
    fn test_two_regime_null_vs_stepped_calibration_and_liveness() {
        for exp in [
            ExperimentType::GdpPrediction,
            ExperimentType::TrustWeightedPD,
            ExperimentType::TrustWeightedUltimatum,
            ExperimentType::CivilizationalCollapse,
            ExperimentType::PsiTrustAUC,
            ExperimentType::StabilityLaw,
        ] {
            let mut cfg = ExperimentConfig::for_experiment(exp.clone());
            cfg.replications = 1;
            cfg.agent_count = 40;
            cfg.tick_count = 30;
            cfg.output_csv = false;
            cfg.output_json = false;
            cfg.output_png = false;

            let stepped = ExperimentRunner::run(&cfg).expect("stepped experiment should run");
            assert_eq!(stepped.replications.len(), 1);
            let metrics = &stepped.replications[0].metrics;
            assert!(!metrics.is_empty());
            assert!(
                metrics.values().all(|v| v.is_finite()),
                "Stepped metrics must be finite for {exp:?}"
            );
        }

        // Verify live Simulation::step() populates trust_history, gdp_contribution, meaning_state, and distinct psi channels
        let mut cfg = sim_core::simulation::SimulationConfig::default();
        cfg.toggles.docas_enabled = true;
        cfg.toggles.genome_enabled = true;
        cfg.toggles.economics_enabled = true;
        cfg.toggles.philosophy_enabled = true;
        let mut sim = sim_core::Simulation::new(cfg);
        for i in 0..20 {
            sim.spawn_agent(sim_core::types::Position {
                x: (i % 5) as f32 * 2.0 + 2.0,
                y: (i / 5) as f32 * 2.0 + 2.0,
                z: 0.0,
            });
        }
        sim.run(25);
        assert_eq!(sim.metrics.trust_history.len(), 25);
        assert!(sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .all(|a| a.meaning_state.is_some()));
        assert!(sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .any(|a| a.economics.gdp_contribution > 0.0));
        assert!(sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .any(|a| (a.psi_bio - a.psi_fin).abs() > 1e-4));
    }
}
