//! Experiment Runner Framework
//!
//! Per §7.6.3 Blocker 3: Required for ALL 26 experiments to produce compliant output

use sim_core::Simulation;

mod export;
mod extractors;
mod extractors_baylor;
mod extractors_bio;
mod extractors_cloaking;
mod extractors_docas;
mod extractors_social;
mod extractors_tfp;
mod extractors_weather;
pub(crate) mod stats;
pub mod types;

pub use types::*;

/// Runner responsible for orchestrating experiment execution
pub struct ExperimentRunner;

impl ExperimentRunner {
    /// Returns an error if the operation fails.
    pub fn run(config: &ExperimentConfig) -> Result<ExperimentResult, ExperimentError> {
        let start_time = std::time::Instant::now();

        println!("Running experiment: {}", config.name);
        println!("  Type: {:?}", config.experiment_type);
        // TAG: surface=simulation owner=research-team rule=SIM-001
        println!(
            "  Agents: {}, Ticks: {}, Replications: {}",
            config.agent_count, config.tick_count, config.replications
        );

        let replications = Self::run_all_replications(config)?;
        let summary = Self::compute_summary(&replications);
        let validation = Self::validate(&summary, &config.acceptance_criteria);

        let mut result = ExperimentResult {
            config: config.clone(),
            replications,
            summary,
            validation: validation.clone(),
            passed: validation.passed,
            csv_path: None,
            manifest_path: None,
            png_paths: Vec::new(),
        };

        Self::generate_all_outputs(config, &mut result)?;

        let elapsed = start_time.elapsed();
        println!("Experiment completed in {elapsed:.2?}");
        println!(
            "Result: {}",
            if result.passed {
                "✅ PASSED"
            } else {
                "❌ FAILED"
            }
        );

        Ok(result)
    }

    #[allow(clippy::unnecessary_wraps)]
    fn run_all_replications(
        config: &ExperimentConfig,
    ) -> Result<Vec<ReplicationResult>, ExperimentError> {
        let mut replications = Vec::with_capacity(config.replications);
        // TAG: surface=simulation owner=research-team rule=SIM-001
        for rep_id in 0..config.replications {
            let seed = config.seed_base + rep_id as u64;
            let rep_result = Self::run_replication(config, rep_id, seed);
            replications.push(rep_result);
            if (rep_id + 1) % 100 == 0 || rep_id == config.replications - 1 {
                println!(
                    "  Completed {}/{} replications",
                    rep_id + 1,
                    config.replications
                );
            }
        }
        Ok(replications)
    }

    fn generate_all_outputs(
        config: &ExperimentConfig,
        result: &mut ExperimentResult,
    ) -> Result<(), ExperimentError> {
        if config.output_csv {
            let csv_path = config.output_dir.join(format!("{}.csv", config.name));
            Self::export_csv(result, &csv_path)?;
            result.csv_path = Some(csv_path);
        }
        if config.output_json {
            let manifest_path = config
                .output_dir
                .join(format!("{}_manifest.json", config.name));
            Self::export_manifest(result, &manifest_path)?;
            result.manifest_path = Some(manifest_path);
        }
        if config.output_png {
            result.png_paths = Self::generate_png_charts(result, &config.output_dir)?;
        }
        Ok(())
    }

    /// Run a single replication
    fn run_replication(
        config: &ExperimentConfig,
        rep_id: usize,
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        seed: u64,
    ) -> ReplicationResult {
        let start_time = std::time::Instant::now();

        // Create and run simulation
        let mut sim_config = config.sim_config.clone();
        sim_config.seed = seed;
        sim_config.max_ticks = config.tick_count;
        sim_config.toggles = config.toggles;
        let mut sim = Simulation::new(sim_config);

        // Spawn agents distributed across the environment grid to avoid O(N^2) singularity
        use rand::rngs::StdRng;
        use rand::{Rng, SeedableRng};
        let mut pos_rng = StdRng::seed_from_u64(seed.wrapping_add(100));
        let max_x = (sim.config.environment.width as f32 - 4.0).max(10.0);
        let max_y = (sim.config.environment.height as f32 - 4.0).max(10.0);
        for _ in 0..config.agent_count {
            let pos = sim_core::types::Position {
                x: pos_rng.gen_range(2.0..max_x),
                y: pos_rng.gen_range(2.0..max_y),
                z: 0.0,
            };
            sim.spawn_agent(pos);
        }

        // Run simulation
        sim.run(config.tick_count);

        // Extract metrics based on experiment type
        let metrics = Self::extract_metrics(&sim, &config.experiment_type);

        let duration_ms = start_time.elapsed().as_millis() as u64;

        ReplicationResult {
            rep_id,
            seed,
            metrics,
            duration_ms,
            success: true,
            error: None,
        }
    }
}

/// Convenience function to execute an experiment by type
pub fn run_experiment(exp_type: ExperimentType) -> Result<ExperimentResult, ExperimentError> {
    let config = ExperimentConfig::for_experiment(exp_type);
    ExperimentRunner::run(&config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn test_null_calibration_and_toggles_enabled() {
        let ling = ExperimentConfig::for_experiment(ExperimentType::SemanticDrift);
        assert!(ling.toggles.language_enabled && ling.toggles.docas_enabled);
        let pde = ExperimentConfig::for_experiment(ExperimentType::Pde4bLambdaCorrelation);
        assert!(pde.toggles.genome_enabled && pde.toggles.docas_enabled);

        // Under an empty/null simulation, extractors must not fabricate passing constants.
        let sim = Simulation::new_default();
        let sem_net = ExperimentRunner::extract_metrics(&sim, &ExperimentType::SemanticNetwork);
        assert_eq!(sem_net.get("trust_centrality").copied(), Some(0.0));
        let phil =
            ExperimentRunner::extract_metrics(&sim, &ExperimentType::PhilosophicalOscillation);
        assert_eq!(phil.get("oscillation_period").copied(), Some(0.0));
        let drift = ExperimentRunner::extract_metrics(&sim, &ExperimentType::SemanticDrift);
        assert_eq!(drift.get("drift_r2").copied(), Some(0.0));
        let weather = ExperimentRunner::extract_metrics(&sim, &ExperimentType::SimD17WeatherGating);
        assert_eq!(weather.get("winter_erosion_pct").copied(), Some(0.0));
        let lam = ExperimentRunner::extract_metrics(&sim, &ExperimentType::LambdaUniversality);
        assert_eq!(lam.get("lambda").copied(), Some(0.0));
        let stab = ExperimentRunner::extract_metrics(&sim, &ExperimentType::StabilityLaw);
        assert_eq!(stab.get("stability_r2").copied(), Some(0.0));
        let cult = ExperimentRunner::extract_metrics(&sim, &ExperimentType::CulturalQuadrants);
        assert_eq!(cult.get("quadrant_r2").copied(), Some(0.0));
        let hof = ExperimentRunner::extract_metrics(&sim, &ExperimentType::HofstedePrediction);
        assert_eq!(hof.get("hofstede_r2").copied(), Some(0.0));
        let ent = ExperimentRunner::extract_metrics(&sim, &ExperimentType::EntropyReduction);
        assert_eq!(ent.get("entropy").copied(), Some(0.0));
        let spec = ExperimentRunner::extract_metrics(&sim, &ExperimentType::SpectralCoherence);
        assert_eq!(spec.get("spectral_coherence").copied(), Some(0.0));
        assert!(ExperimentRunner::binary_entropy_bits(0.0).is_finite());
        assert_eq!(ExperimentRunner::binary_entropy_bits(0.0), 0.0);
        assert_eq!(ExperimentRunner::binary_entropy_bits(1.0), 0.0);
        let gdp = ExperimentRunner::extract_metrics(&sim, &ExperimentType::GdpPrediction);
        assert_eq!(gdp.get("gdp_r2").copied(), Some(0.0));
        let pd = ExperimentRunner::extract_metrics(&sim, &ExperimentType::TrustWeightedPD);
        assert_eq!(pd.get("trust_eu_correlation").copied(), Some(0.0));
        let ult = ExperimentRunner::extract_metrics(&sim, &ExperimentType::TrustWeightedUltimatum);
        assert_eq!(ult.get("trust_offer_correlation").copied(), Some(0.0));
        let col = ExperimentRunner::extract_metrics(&sim, &ExperimentType::CivilizationalCollapse);
        assert_eq!(col.get("collapse_accuracy").copied(), Some(0.0));
    }

    #[test]
    fn test_compute_summary_bessel_std_midpoint_median_and_student_t_ci() {
        let reps: Vec<ReplicationResult> = [1.0_f64, 2.0, 3.0, 4.0]
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let mut m = HashMap::new();
                m.insert("x".to_string(), v);
                ReplicationResult {
                    rep_id: i,
                    seed: 42 + i as u64,
                    metrics: m,
                    duration_ms: 1,
                    success: true,
                    error: None,
                }
            })
            .collect();

        let summary = ExperimentRunner::compute_summary(&reps);
        assert_eq!(summary.means.get("x").copied(), Some(2.5));
        assert_eq!(summary.medians.get("x").copied(), Some(2.5));
        // Sample variance = ((1.5^2 + 0.5^2) * 2) / 3 = 5 / 3
        let expected_std = (5.0_f64 / 3.0).sqrt();
        assert!((summary.stds["x"] - expected_std).abs() < 1e-12);

        let crit = AcceptanceCriterion::in_range("x", 0.0, 5.0, "bounded");
        let val = ExperimentRunner::validate(&summary, &[crit]);
        let (lo, hi) = val.confidence_intervals["x"];
        let t_3 = crate::stats::student_t_975_crit(3);
        let expected_half = t_3 * expected_std / 2.0;
        assert!((lo - (2.5 - expected_half)).abs() < 1e-12);
        assert!((hi - (2.5 + expected_half)).abs() < 1e-12);
    }

    #[test]
    fn test_pharmacology_null_tick_zero_and_signed_anova() {
        let mut sim = Simulation::new_default();
        for i in 0..10 {
            sim.spawn_agent(sim_core::types::Position {
                x: 2.0 + i as f32,
                y: 2.0,
                z: 0.0,
            });
        }
        // Unstepped simulation (tick == 0): must report exact 0.0 (no fabricated +0.20 lift).
        let pde0 = ExperimentRunner::extract_metrics(&sim, &ExperimentType::Pde4bPharmacology);
        assert_eq!(pde0.get("pharm_effect_size").copied(), Some(0.0));
        let emo0 = ExperimentRunner::extract_metrics(&sim, &ExperimentType::EmotionPharmacology);
        assert_eq!(emo0.get("emotion_pharm_r2").copied(), Some(0.0));

        // Negative trust drop must produce negative signed Glass's delta (never masked by .abs()).
        sim.tick = 5;
        for agent in &mut sim.agents {
            agent.docas.levels = [0.05, 0.05, 0.90, 0.90, 0.05];
        }
        let pde_neg = ExperimentRunner::extract_metrics(&sim, &ExperimentType::Pde4bPharmacology);
        assert!(
            pde_neg["pharm_effect_size"] < 0.0,
            "Negative trust shift must yield negative pharm_effect_size, got {}",
            pde_neg["pharm_effect_size"]
        );
        let emo_neg = ExperimentRunner::extract_metrics(&sim, &ExperimentType::EmotionPharmacology);
        assert!(
            emo_neg["emotion_pharm_r2"] > 0.0 && emo_neg["emotion_pharm_r2"] <= 1.0,
            "Bounded ANOVA eta^2 expected in (0, 1], got {}",
            emo_neg["emotion_pharm_r2"]
        );
    }
}
