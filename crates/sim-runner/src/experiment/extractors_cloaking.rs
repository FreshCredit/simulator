//! Visual cloaking experiment metric extractors

use super::ExperimentRunner;
use crate::stats::bca_bootstrap_ci;
use rand::SeedableRng;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_visual_cloaking(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        let kappas: Vec<f32> = sim.agents.iter().map(|a| a.cognitive_bandwidth).collect();
        let eval = sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
            &sim.config.visual_cloaking,
            &kappas,
            false,
        );
        let transparent_stimulus =
            sim_core::visual_cloaking::VisualAgreementStimulus::fair_benchmark();
        let eval_trans =
            sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                &transparent_stimulus,
                &kappas,
                false,
            );
        metrics.insert(
            "decile_odds_ratio".to_string(),
            eval.odds_ratio_d1_vs_d10 as f64,
        );
        metrics.insert(
            "excess_exploitation_gap".to_string(),
            eval.excess_exploitation_gap as f64,
        );
        let mut pred_diffs = Vec::with_capacity(5);
        for s_idx in 5..10 {
            let chi_s = sim_core::visual_cloaking::StimulusBattery27::empirical_branch_a_chi(s_idx);
            let stim_s =
                sim_core::visual_cloaking::VisualAgreementStimulus::with_cloaking_ratio(chi_s);
            let eval_s =
                sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                    &stim_s, &kappas, false,
                );
            let u_cloak = eval_s.decile_uptake_rates.iter().sum::<f32>() / 10.0;
            let u_trans = eval_trans.decile_uptake_rates.iter().sum::<f32>() / 10.0;
            pred_diffs.push((u_cloak - u_trans) as f64);
        }
        let obs_pred_diff = pred_diffs.iter().sum::<f64>() / pred_diffs.len().max(1) as f64;
        let (ci_low, ci_high) =
            bca_bootstrap_ci(&pred_diffs, crate::stats::mean, 200, 0.05, sim.config.seed);
        metrics.insert("bca_ci_lower".to_string(), ci_low);
        metrics.insert("bca_ci_upper".to_string(), ci_high);
        let p_perm = Self::compute_cloaking_permutation_p(
            &kappas,
            &eval_trans,
            obs_pred_diff,
            sim.config.seed,
        );
        metrics.insert("permutation_p_value".to_string(), p_perm);
    }

    fn compute_cloaking_permutation_p(
        kappas: &[f32],
        eval_trans: &sim_core::visual_cloaking::DecileVulnerabilityGradient,
        obs_pred_diff: f64,
        seed: u64,
    ) -> f64 {
        let n_perms = 500;
        let mut perm_rng = rand::rngs::StdRng::seed_from_u64(seed);
        use rand::seq::SliceRandom;
        let mut chis: Vec<f32> = (0..27)
            .map(sim_core::visual_cloaking::StimulusBattery27::empirical_branch_a_chi)
            .collect();
        let mut perm_count = 0usize;
        for _ in 0..n_perms {
            chis.shuffle(&mut perm_rng);
            let mut null_diff_sum = 0.0f64;
            for &chi in &chis[5..10] {
                let stim_s =
                    sim_core::visual_cloaking::VisualAgreementStimulus::with_cloaking_ratio(chi);
                let eval_s =
                    sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                        &stim_s, kappas, false,
                    );
                let u_cloak = eval_s.decile_uptake_rates.iter().sum::<f32>() / 10.0;
                let u_trans = eval_trans.decile_uptake_rates.iter().sum::<f32>() / 10.0;
                null_diff_sum += (u_cloak - u_trans) as f64;
            }
            if null_diff_sum / 5.0 >= obs_pred_diff {
                perm_count += 1;
            }
        }
        // Phipson-Smyth (2010) exact permutation p-value: (b + 1) / (M + 1)
        (perm_count as f64 + 1.0) / (n_perms as f64 + 1.0)
    }
}
