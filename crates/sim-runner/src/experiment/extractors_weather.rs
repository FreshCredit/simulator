//! Weather gating experiment metric extractors

use super::ExperimentRunner;
use rand::SeedableRng;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_weather_gating(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        let kappas: Vec<f32> = sim.agents.iter().map(|a| a.cognitive_bandwidth).collect();
        let predatory = &sim.config.visual_cloaking;
        let eval_base = sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
            predatory, &kappas, false,
        );
        let kappas_heatwave: Vec<f32> = kappas
            .iter()
            .map(|&k| (k / 1.50).clamp(0.01, 0.99))
            .collect();
        let eval_heatwave =
            sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                predatory,
                &kappas_heatwave,
                false,
            );
        let eval_shielded =
            sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                predatory,
                &kappas_heatwave,
                true,
            );
        let p_base = eval_base.decile_uptake_rates.iter().sum::<f32>() / 10.0;
        let p_heatwave = eval_heatwave.decile_uptake_rates.iter().sum::<f32>() / 10.0;
        let p_shielded = eval_shielded.decile_uptake_rates.iter().sum::<f32>() / 10.0;
        let rr_heatwave = if kappas.is_empty() || p_base <= f32::EPSILON {
            0.0
        } else {
            p_heatwave / p_base
        };
        let shield_reduction = p_heatwave - p_shielded;
        let delta_c1 = (p_heatwave - p_base).max(0.0);
        let winter_erosion: f32 =
            if sim.agents.is_empty() || !sim.config.environment.weather_enabled {
                0.0
            } else {
                let low_bandwidth_frac = sim
                    .agents
                    .iter()
                    .filter(|a| {
                        predatory.disclaimer_discovery_probability(a.cognitive_bandwidth) < 0.50
                    })
                    .count() as f32
                    / sim.agents.len() as f32;
                let temp_deficit = ((20.0 - sim.environment.weather.temperature()).max(0.0) / 30.0)
                    .clamp(0.0, 1.0);
                low_bandwidth_frac * (0.15 + 0.15 * temp_deficit)
            };
        let p_perm_weather =
            Self::compute_weather_permutation_p(&kappas, predatory, delta_c1, sim.config.seed);
        metrics.insert("heatwave_relative_risk".to_string(), rr_heatwave as f64);
        metrics.insert("winter_erosion_pct".to_string(), winter_erosion as f64);
        metrics.insert(
            "weather_shield_reduction".to_string(),
            shield_reduction as f64,
        );
        metrics.insert("weather_permutation_p_value".to_string(), p_perm_weather);
    }

    fn compute_weather_permutation_p(
        kappas: &[f32],
        predatory: &sim_core::visual_cloaking::VisualAgreementStimulus,
        delta_c1: f32,
        seed: u64,
    ) -> f64 {
        let n_perms = 500;
        let mut perm_rng = rand::rngs::StdRng::seed_from_u64(seed);
        use rand::seq::SliceRandom;
        let n_agents = kappas.len();
        let mut thermal_factors = vec![1.0f32; n_agents];
        for slot in thermal_factors.iter_mut().skip(n_agents / 2) {
            *slot = 1.50f32;
        }
        let mut perm_count_weather = 0usize;
        for _ in 0..n_perms {
            thermal_factors.shuffle(&mut perm_rng);
            let (mut sum_base, mut count_base, mut sum_heat, mut count_heat) =
                (0.0f32, 0usize, 0.0f32, 0usize);
            for (i, &k) in kappas.iter().enumerate() {
                let f_th = thermal_factors[i];
                let is_pred =
                    predatory.disclaimer_discovery_probability((k / f_th).clamp(0.01, 0.99)) < 0.50;
                if f_th > 1.2 {
                    sum_heat += f32::from(is_pred);
                    count_heat += 1;
                } else {
                    sum_base += f32::from(is_pred);
                    count_base += 1;
                }
            }
            let null_diff =
                (sum_heat / count_heat.max(1) as f32) - (sum_base / count_base.max(1) as f32);
            if null_diff >= delta_c1 {
                perm_count_weather += 1;
            }
        }
        // Phipson-Smyth (2010) exact permutation p-value: (b + 1) / (M + 1)
        (perm_count_weather as f64 + 1.0) / (n_perms as f64 + 1.0)
    }
}
