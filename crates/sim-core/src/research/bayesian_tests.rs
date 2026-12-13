use super::*;

fn create_test_model(name: &str) -> BayesianModel {
    BayesianModel {
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        name: name.to_string(),
        parameters: vec![
            Parameter {
                name: "mu".to_string(),
                prior_mean: 0.0,
                prior_std: 1.0,
                posterior_mean: None,
                posterior_std: None,
            },
            Parameter {
                name: "sigma".to_string(),
                prior_mean: 1.0,
                prior_std: 0.5,
                posterior_mean: None,
                posterior_std: None,
            },
        ],
        likelihood: LikelihoodFunction::Gaussian,
        prior: PriorDistribution::Gaussian,
    }
}

#[test]
fn test_log_likelihood_rejects_out_of_support_parameters() {
    let validator = BayesianValidator::default();
    let mut model = create_test_model("gaussian");
    let data = vec![1.0, 2.0, 3.0];

    // Non-positive std in Gaussian
    assert_eq!(
        validator.log_likelihood(&[1.0, 0.0], &data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[1.0, -1.0], &data, &model),
        f64::NEG_INFINITY
    );

    // Binomial out of (0, 1)
    model.likelihood = LikelihoodFunction::Binomial;
    assert_eq!(
        validator.log_likelihood(&[0.0], &data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[1.0], &data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[-0.5], &data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[1.5], &data, &model),
        f64::NEG_INFINITY
    );

    // Poisson / Exponential non-positive rate
    model.likelihood = LikelihoodFunction::Poisson;
    assert_eq!(
        validator.log_likelihood(&[0.0], &data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[-2.0], &data, &model),
        f64::NEG_INFINITY
    );

    model.likelihood = LikelihoodFunction::Exponential;
    assert_eq!(
        validator.log_likelihood(&[0.0], &data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[-1.0], &data, &model),
        f64::NEG_INFINITY
    );
}

#[test]
fn test_approximate_posterior() {
    let validator = BayesianValidator::default();
    let mut model = create_test_model("test");

    use rand::Rng;
    use rand::SeedableRng;
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);
    let data: Vec<f64> = (0..100).map(|_| 5.0 + (rng.gen::<f64>() - 0.5)).collect();

    // TAG: surface=simulation owner=research-team rule=SIM-001
    let posterior = validator.approximate_posterior(&mut model, &data);

    assert!(posterior.acceptance_rate > 0.0);
    assert_eq!(posterior.samples.len(), 1000);
    assert!(model.parameters[0].posterior_mean.unwrap().is_finite());
    assert!(model.parameters[1].posterior_mean.unwrap().is_finite());
}

#[test]
fn test_bic() {
    let validator = BayesianValidator::default();
    let model = create_test_model("test");
    let data = vec![1.0, 2.0, 3.0, 4.0, 5.0];

    let bic = validator.bic(&model, &data);
    assert!(bic.is_finite());
}

#[test]
fn test_model_comparison() {
    let validator = BayesianValidator::default();
    let models = vec![create_test_model("model1"), create_test_model("model2")];
    let data = vec![1.0, 2.0, 3.0, 4.0, 5.0];

    let comparison = validator.compare_models(&models, &data);
    assert_eq!(comparison.fits.len(), 2);
}

#[test]
fn test_credible_interval() {
    let samples: Vec<f64> = (0..1000).map(|i| i as f64 / 100.0).collect();
    let (lower, upper) = BayesianValidator::credible_interval(&samples, 0.95);

    assert!(lower < upper);
    assert!(lower >= 0.0);
}

#[test]
fn test_bayes_factor_boundary_and_overflow_safety() {
    let validator = BayesianValidator::default();
    let m1 = create_test_model("m1");
    let m2 = create_test_model("m2");
    let data = vec![1.0, 2.0, 3.0, 4.0, 5.0];

    let bf = validator.bayes_factor(&m1, &m2, &data);
    assert!(!bf.is_nan());
    assert!(bf > 0.0);

    // Identical models yield BF ~ 1.0
    assert!((bf - 1.0).abs() < 1e-6);
}

#[test]
fn test_ln_gamma_euler_reflection_exactness() {
    // Γ(0.5) = sqrt(π) => ln(Γ(0.5)) = 0.5 * ln(π)
    let half_exact = 0.5 * std::f64::consts::PI.ln();
    assert!((ln_gamma(0.5) - half_exact).abs() < 1e-12);

    // Euler reflection identity: ln(Γ(z)) + ln(Γ(1-z)) = ln(π / sin(πz))
    let z1 = 0.25;
    let expected_sum1 = (std::f64::consts::PI / (std::f64::consts::PI * z1).sin()).ln();
    assert!(((ln_gamma(z1) + ln_gamma(1.0 - z1)) - expected_sum1).abs() < 1e-12);

    let z2 = 0.1;
    let expected_sum2 = (std::f64::consts::PI / (std::f64::consts::PI * z2).sin()).ln();
    assert!(((ln_gamma(z2) + ln_gamma(1.0 - z2)) - expected_sum2).abs() < 1e-12);
}

#[test]
fn test_approximate_posterior_clamps_boundary_parameters() {
    let validator = BayesianValidator::new(McmcConfig {
        n_samples: 100,
        burn_in: 20,
        thinning: 1,
        step_size: 0.05,
        seed: Some(42),
    });

    let mut beta_model = BayesianModel {
        name: "beta_test".to_string(),
        parameters: vec![Parameter {
            name: "p".to_string(),
            prior_mean: 0.0,
            prior_std: 0.5,
            posterior_mean: None,
            posterior_std: None,
        }],
        likelihood: LikelihoodFunction::Binomial,
        prior: PriorDistribution::Beta,
    };
    let data = vec![1.0, 1.0, 0.0, 1.0];
    let post = validator.approximate_posterior(&mut beta_model, &data);
    assert!(post.samples.len() == 100);
    let p_mean = beta_model.parameters[0].posterior_mean.unwrap();
    assert!(p_mean.is_finite() && p_mean > 0.0 && p_mean < 1.0);
}

#[test]
fn test_frozen_chain_ess_is_one() {
    let validator = BayesianValidator::new(McmcConfig {
        n_samples: 50,
        burn_in: 0,
        thinning: 1,
        step_size: 0.0, // step size 0 => 100% frozen/stuck chain
        seed: Some(42),
    });

    let mut model = create_test_model("frozen");
    let data = vec![1.0, 2.0, 3.0];
    let post = validator.approximate_posterior(&mut model, &data);
    assert_eq!(post.effective_sample_size, 1.0);
}

#[test]
fn test_posterior_predictive_check_deterministic_with_seed() {
    let validator = BayesianValidator::new(McmcConfig {
        seed: Some(1337),
        ..Default::default()
    });
    let model = create_test_model("gaussian");
    let data = vec![1.0, 2.0, 3.0, 4.0, 5.0];

    let ppc1 = validator.posterior_predictive_check(&model, &data, 50);
    let ppc2 = validator.posterior_predictive_check(&model, &data, 50);

    assert_eq!(ppc1.p_value, ppc2.p_value);
    assert!((ppc1.replicated_mean - ppc2.replicated_mean).abs() < 1e-12);
}

#[test]
fn test_log_likelihood_rejects_nan_and_negative_data() {
    let validator = BayesianValidator::default();
    let mut model = create_test_model("gaussian");
    let nan_data = vec![1.0, f64::NAN, 3.0];
    let empty_data: Vec<f64> = vec![];

    assert_eq!(
        validator.log_likelihood(&[1.0, 1.0], &nan_data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[1.0, 1.0], &empty_data, &model),
        f64::NEG_INFINITY
    );

    model.likelihood = LikelihoodFunction::Binomial;
    assert_eq!(
        validator.log_likelihood(&[0.5], &nan_data, &model),
        f64::NEG_INFINITY
    );

    model.likelihood = LikelihoodFunction::Poisson;
    let neg_data = vec![1.0, -2.0, 3.0];
    assert_eq!(
        validator.log_likelihood(&[2.0], &nan_data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[2.0], &neg_data, &model),
        f64::NEG_INFINITY
    );

    model.likelihood = LikelihoodFunction::Exponential;
    assert_eq!(
        validator.log_likelihood(&[1.5], &nan_data, &model),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[1.5], &neg_data, &model),
        f64::NEG_INFINITY
    );
}

#[test]
fn test_moment_matching_prior_mean_preservation() {
    for &target_mean in &[0.1, 0.3, 0.5, 0.7, 0.9] {
        for &std in &[0.001, 0.05, 0.2, 0.9] {
            let (alpha, beta) = beta_moments_to_params(target_mean, std);
            let recovered_mean = alpha / (alpha + beta);
            assert!(
                (recovered_mean - target_mean).abs() < 1e-6,
                "Beta mean mismatch: target {target_mean}, got {recovered_mean} with std {std}"
            );
        }
    }

    for &target_mean in &[0.5, 2.0, 5.0, 25.0] {
        for &std in &[0.0001, 0.01, 0.5, 2.0, 10.0] {
            let (shape, rate) = gamma_moments_to_params(target_mean, std);
            let recovered_mean = shape / rate;
            assert!(
                (recovered_mean - target_mean).abs() < 1e-6,
                "Gamma mean mismatch: target {target_mean}, got {recovered_mean} with std {std}"
            );
        }
    }
}

#[test]
fn test_bic_uses_binarized_and_rounded_mles_matching_likelihoods() {
    let validator = BayesianValidator::default();
    let mut binom = create_test_model("binom");
    binom.likelihood = LikelihoodFunction::Binomial;
    binom.parameters = vec![Parameter {
        name: "p".to_string(),
        prior_mean: 0.5,
        prior_std: 0.2,
        posterior_mean: None,
        posterior_std: None,
    }];
    // Fractional observations [0.9, 0.9, 0.4, 0.4]: binarized MLE p_hat = 0.5 (2/4 >= 0.5),
    // whereas unbinarized sample_mean = 0.65. Exact BIC must match MLE at p_hat = 0.5!
    let data = vec![0.9, 0.9, 0.4, 0.4];
    let exact_ll = validator.log_likelihood(&[0.5], &data, &binom);
    let expected_bic = -2.0 * exact_ll + (4.0f64).ln();
    assert!((validator.bic(&binom, &data) - expected_bic).abs() < 1e-12);

    let mut pois = create_test_model("pois");
    pois.likelihood = LikelihoodFunction::Poisson;
    pois.parameters = vec![Parameter {
        name: "lambda".to_string(),
        prior_mean: 2.0,
        prior_std: 1.0,
        posterior_mean: None,
        posterior_std: None,
    }];
    // Fractional observations [1.4, 2.4]: rounded k = [1, 2], so lambda_hat = 1.5 (not 1.9).
    let p_data = vec![1.4, 2.4];
    let exact_p_ll = validator.log_likelihood(&[1.5], &p_data, &pois);
    let expected_p_bic = -2.0 * exact_p_ll + (2.0f64).ln();
    assert!((validator.bic(&pois, &p_data) - expected_p_bic).abs() < 1e-12);
}

#[test]
fn test_geyer_ips_ess_and_binomial_domain_rejection() {
    // 1. Correlated AR(1) chain with rho = 0.9: true asymptotic tau = (1 + 0.9)/(1 - 0.9) = 19,
    //    so ESS for n=1000 should be much smaller than 1000 (roughly ~50-100), not inflated.
    let n = 1000;
    let mut chain = Vec::with_capacity(n);
    let mut x = 0.0_f64;
    let mut rng_state = 0x1234_5678_9ABC_DEF0_u64;
    for _ in 0..n {
        rng_state = rng_state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let u = ((rng_state >> 33) as f64 / (u32::MAX as f64)) - 0.5;
        x = 0.9 * x + u;
        chain.push(x);
    }
    let mean = chain.iter().sum::<f64>() / n as f64;
    let var = chain.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
    let ess = geyer_ips_ess(&chain, mean, var);
    assert!(
        ess > 5.0 && ess < 200.0,
        "Correlated AR(1) ESS should reflect multi-lag autocorrelation, got {ess}"
    );

    // 2. Out-of-[0, 1] observations must be rejected by binomial_log_likelihood
    let validator = BayesianValidator::default();
    let mut binom = create_test_model("binom_domain");
    binom.likelihood = LikelihoodFunction::Binomial;
    assert_eq!(
        validator.log_likelihood(&[0.5], &[0.0, 1.0, 42.0], &binom),
        f64::NEG_INFINITY
    );
    assert_eq!(
        validator.log_likelihood(&[0.5], &[-0.1, 1.0], &binom),
        f64::NEG_INFINITY
    );
}

#[test]
fn test_model_evidence_matches_exact_beta_binomial_and_gamma_poisson_conjugates() {
    let validator = BayesianValidator::default();

    // 1. Beta-Binomial conjugate marginal likelihood:
    //    p ~ Beta(a=2, b=2), k=35 successes in n=50 trials.
    //    Exact log marginal (for Bernoulli product likelihood): ln(B(a+k, b+n-k) / B(a, b))
    let a = 2.0_f64;
    let b = 2.0_f64;
    // Prior std for Beta(2, 2) with mean 0.5: sqrt((2*2)/(16*5)) = sqrt(1/20)
    let beta_prior_std = (1.0_f64 / 20.0).sqrt();
    let binom = BayesianModel {
        name: "beta_binom".to_string(),
        parameters: vec![Parameter {
            name: "p".to_string(),
            prior_mean: 0.5,
            prior_std: beta_prior_std,
            posterior_mean: None, // Unmutated model (same as compare_models!)
            posterior_std: None,
        }],
        likelihood: LikelihoodFunction::Binomial,
        prior: PriorDistribution::Beta,
    };
    let mut data = vec![1.0; 35];
    data.extend(vec![0.0; 15]);
    let exact_log_marg = (ln_gamma(a + 35.0) + ln_gamma(b + 15.0) - ln_gamma(a + b + 50.0))
        - (ln_gamma(a) + ln_gamma(b) - ln_gamma(a + b));
    let laplace_log_marg = validator.model_evidence(&binom, &data);
    assert!(
        (laplace_log_marg - exact_log_marg).abs() < 0.05,
        "Beta-Binomial Laplace evidence ({laplace_log_marg:.4}) must match exact conjugate ({exact_log_marg:.4})"
    );

    // 2. Gamma-Poisson conjugate marginal likelihood:
    //    lambda ~ Gamma(shape=4, rate=2) => prior_mean=2, prior_std=1.
    //    Exact log marginal = a*ln(b) - lnGamma(a) + lnGamma(a + sum_y) - (a+sum_y)*ln(b + n) - sum_i ln(y_i!)
    let pois = BayesianModel {
        name: "gamma_pois".to_string(),
        parameters: vec![Parameter {
            name: "lambda".to_string(),
            prior_mean: 2.0,
            prior_std: 1.0,
            posterior_mean: None,
            posterior_std: None,
        }],
        likelihood: LikelihoodFunction::Poisson,
        prior: PriorDistribution::Gamma,
    };
    let p_data: Vec<f64> = (0..40)
        .map(|i| if i % 2 == 0 { 3.0 } else { 5.0 })
        .collect();
    let sum_y: f64 = p_data.iter().sum();
    let n_p = p_data.len() as f64;
    let sum_log_fact: f64 = p_data.iter().map(|&y| ln_gamma(y + 1.0)).sum();
    let exact_pois_marg = 4.0 * (2.0_f64).ln() - ln_gamma(4.0) + ln_gamma(4.0 + sum_y)
        - (4.0 + sum_y) * (2.0 + n_p).ln()
        - sum_log_fact;
    let laplace_pois = validator.model_evidence(&pois, &p_data);
    assert!(
        (laplace_pois - exact_pois_marg).abs() < 0.05,
        "Gamma-Poisson Laplace evidence ({laplace_pois:.4}) must match exact conjugate ({exact_pois_marg:.4})"
    );
}

#[test]
fn test_ppc_distinguishes_binomial_bias_and_uses_phipson_smyth_bounds() {
    let validator = BayesianValidator::new(McmcConfig {
        seed: Some(77),
        ..Default::default()
    });
    let mut binom_wrong = BayesianModel {
        name: "binom_08".to_string(),
        parameters: vec![Parameter {
            name: "p".to_string(),
            prior_mean: 0.8,
            prior_std: 0.02,
            posterior_mean: Some(0.8),
            posterior_std: Some(0.01),
        }],
        likelihood: LikelihoodFunction::Binomial,
        prior: PriorDistribution::Beta,
    };
    // Data generated from p=0.2 has identical Bernoulli variance 0.16 to p=0.8,
    // so only a Binomial-mean discrepancy detects the mismatch!
    let data_02: Vec<f64> = (0..50).map(|i| if i < 10 { 1.0 } else { 0.0 }).collect();
    let ppc_wrong = validator.posterior_predictive_check(&binom_wrong, &data_02, 99);
    assert!(
        ppc_wrong.p_value > 0.95 && ppc_wrong.model_fit == "poor",
        "PPC must detect p=0.8 vs p=0.2 mismatch: p={}, fit={}",
        ppc_wrong.p_value,
        ppc_wrong.model_fit
    );
    assert!(ppc_wrong.p_value <= 1.0 && ppc_wrong.p_value >= 1.0 / 100.0);

    binom_wrong.parameters[0].posterior_mean = Some(0.2);
    let ppc_right = validator.posterior_predictive_check(&binom_wrong, &data_02, 99);
    assert_eq!(ppc_right.model_fit, "good");
}

#[test]
fn test_bayes_factor_distinguishes_priors_and_matches_conjugate_ratio() {
    let validator = BayesianValidator::default();
    let data = vec![1.0; 18]; // 18/20 successes
    let mut mixed = data.clone();
    mixed.extend(vec![0.0; 2]);

    let m_good_prior = BayesianModel {
        name: "good_prior".to_string(),
        parameters: vec![Parameter {
            name: "p".to_string(),
            prior_mean: 0.85,
            prior_std: 0.1,
            posterior_mean: None,
            posterior_std: None,
        }],
        likelihood: LikelihoodFunction::Binomial,
        prior: PriorDistribution::Beta,
    };
    let m_bad_prior = BayesianModel {
        name: "bad_prior".to_string(),
        parameters: vec![Parameter {
            name: "p".to_string(),
            prior_mean: 0.15,
            prior_std: 0.1,
            posterior_mean: None,
            posterior_std: None,
        }],
        likelihood: LikelihoodFunction::Binomial,
        prior: PriorDistribution::Beta,
    };

    let bf = validator.bayes_factor(&m_good_prior, &m_bad_prior, &mixed);
    assert!(
        bf > 10.0,
        "Bayes factor must strongly favor the well-calibrated prior over the miscalibrated prior (got {bf})"
    );

    // 1-parameter Gaussian likelihood with fixed std=1.0 must produce finite evidence
    let g1 = BayesianModel {
        name: "gauss_1p".to_string(),
        parameters: vec![Parameter {
            name: "mu".to_string(),
            prior_mean: 0.0,
            prior_std: 2.0,
            posterior_mean: None,
            posterior_std: None,
        }],
        likelihood: LikelihoodFunction::Gaussian,
        prior: PriorDistribution::Gaussian,
    };
    let ev_g1 = validator.model_evidence(&g1, &[1.0, 1.5, 0.8, 1.2]);
    assert!(
        ev_g1.is_finite(),
        "1-parameter Gaussian evidence must be finite"
    );
}

#[test]
fn test_vehtari_split_r_hat_detects_bimodal_non_mixing_and_verifies_convergence() {
    // Unmixed bimodal chains trapped around -5 and +5 must show high split-Rhat and tiny ESS
    let c1: Vec<f64> = (0..200)
        .map(|i| -5.0 + 0.02 * ((i as f64 * 0.7).sin()))
        .collect();
    let c2: Vec<f64> = (0..200)
        .map(|i| 5.0 + 0.02 * ((i as f64 * 0.7).cos()))
        .collect();
    let (rhat_bad, ess_bad) = split_r_hat_and_ess(&[c1, c2]);
    assert!(
        rhat_bad > 1.5,
        "Bimodal non-mixing chains must produce rank-Rhat > 1.5, got {rhat_bad}"
    );
    assert!(
        ess_bad <= 10.0,
        "Non-mixing chains must have tiny ESS, got {ess_bad}"
    );

    // Stationary MCMC posterior on Gaussian data must mix cleanly with split-Rhat < 1.05
    let validator = BayesianValidator::new(McmcConfig {
        n_samples: 2000,
        burn_in: 500,
        thinning: 2,
        step_size: 0.25,
        seed: Some(42),
    });
    let mut model = create_test_model("converged");
    let data = vec![-0.8, 0.4, 1.1, -0.3, 0.9, -1.2, 0.5, 0.2];
    let post = validator.approximate_posterior(&mut model, &data);
    assert!(
        post.max_split_r_hat < 1.05,
        "Converged chains should have split-Rhat < 1.05, got {}",
        post.max_split_r_hat
    );
}

#[test]
fn test_folded_rank_rhat_catches_equal_mean_scale_mismatch_and_cauchy_ties() {
    // Equal-mean 100x scale mismatch (raw split-Rhat fails at ~1.00; folded rank-Rhat catches > 1.15)
    let narrow: Vec<f64> = (0..200).map(|i| 0.1 * ((i as f64 * 1.3).sin())).collect();
    let wide: Vec<f64> = (0..200).map(|i| 15.0 * ((i as f64 * 1.7).cos())).collect();
    let (rhat_scale, _) = split_r_hat_and_ess(&[narrow, wide]);
    assert!(
        rhat_scale > 1.15,
        "Folded rank-Rhat must catch equal-mean scale mismatch, got {rhat_scale}"
    );

    // Metropolis tie repeats with identical chains should remain well-mixed (< 1.05)
    let tie_c1: Vec<f64> = (0..200).map(|i| ((i / 4) % 5) as f64).collect();
    let tie_c2: Vec<f64> = (0..200).map(|i| (((i + 2) / 4) % 5) as f64).collect();
    let (rhat_ties, ess_ties) = split_r_hat_and_ess(&[tie_c1, tie_c2]);
    assert!(rhat_ties.is_finite() && ess_ties >= 1.0);
}

#[test]
fn test_bic_scale_invariance_picomolar_gaussian() {
    let validator = BayesianValidator::default();
    let model = BayesianModel {
        name: "picomolar".to_string(),
        parameters: vec![
            Parameter {
                name: "mu".to_string(),
                prior_mean: 2e-9,
                prior_std: 1e-9,
                posterior_mean: None,
                posterior_std: None,
            },
            Parameter {
                name: "sigma".to_string(),
                prior_mean: 1e-9,
                prior_std: 5e-10,
                posterior_mean: None,
                posterior_std: None,
            },
        ],
        likelihood: LikelihoodFunction::Gaussian,
        prior: PriorDistribution::Gaussian,
    };
    let data: Vec<f64> = vec![1e-9, 2e-9, 3e-9, 2e-9];
    let exact_sd = (data.iter().map(|&x| (x - 2e-9).powi(2)).sum::<f64>() / 4.0).sqrt();
    let exact_ll = validator.log_likelihood(&[2e-9, exact_sd], &data, &model);
    let expected_bic = -2.0 * exact_ll + 2.0 * (4.0_f64).ln();
    assert!(
        (validator.bic(&model, &data) - expected_bic).abs() < 1e-9,
        "Picomolar Gaussian BIC must not clamp sigma MLE to 1e-5"
    );
}

#[test]
fn test_split_r_hat_and_geyer_ess_scale_equivariant_at_femtomolar() {
    let base_c1: Vec<f64> = (0..120)
        .map(|i| 1.0 + 0.05 * ((i as f64) * 0.7).sin())
        .collect();
    let base_c2: Vec<f64> = (0..120)
        .map(|i| 1.0 + 0.05 * ((i as f64) * 0.9).cos())
        .collect();
    let micro_c1: Vec<f64> = base_c1.iter().map(|v| v * 1e-15).collect();
    let micro_c2: Vec<f64> = base_c2.iter().map(|v| v * 1e-15).collect();
    let (r_base, e_base) = split_r_hat_and_ess(&[base_c1.clone(), base_c2]);
    let (r_micro, e_micro) = split_r_hat_and_ess(&[micro_c1.clone(), micro_c2]);
    assert!((r_base - r_micro).abs() < 1e-9);
    assert!((e_base - e_micro).abs() < 1e-9);

    let mean_b = base_c1.iter().sum::<f64>() / (base_c1.len() as f64);
    let var_b =
        base_c1.iter().map(|&x| (x - mean_b).powi(2)).sum::<f64>() / ((base_c1.len() - 1) as f64);
    let mean_m = micro_c1.iter().sum::<f64>() / (micro_c1.len() as f64);
    let var_m =
        micro_c1.iter().map(|&x| (x - mean_m).powi(2)).sum::<f64>() / ((micro_c1.len() - 1) as f64);
    let ess_b = geyer_ips_ess(&base_c1, mean_b, var_b);
    let ess_m = geyer_ips_ess(&micro_c1, mean_m, var_m);
    assert!(ess_m > 10.0 && (ess_b - ess_m).abs() < 1e-9);
}
