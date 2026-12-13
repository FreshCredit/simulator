use super::ols::fit_ols;
use super::*;

#[test]
fn test_wing_kristofferson_decomposition() {
    let itis = [500.0, 485.0, 515.0, 490.0, 510.0, 495.0, 505.0];
    let wk = wing_kristofferson_decomposition(&itis).expect("WK decomposition should succeed");
    assert!((wk.mean_iti_ms - 500.0).abs() < 1e-6);
    assert!(wk.cv_iti_pct > 0.0);
    assert!(wk.sigma_clock_sq >= 0.0);
    assert!(wk.sigma_motor_sq >= 0.0);
}

#[test]
fn test_wing_kristofferson_drift_invariance() {
    let mut drifting_itis = Vec::new();
    for t in 0..20 {
        let motor_noise = if t % 2 == 0 { -10.0 } else { 10.0 };
        drifting_itis.push(500.0 + 3.0 * (t as f64) + motor_noise);
    }
    let wk = wing_kristofferson_decomposition(&drifting_itis).expect("Drifting WK should succeed");
    assert!(
        wk.sigma_motor_sq > 50.0,
        "Motor delay variance must survive linear drift detrending, got {}",
        wk.sigma_motor_sq
    );
    assert!(
        wk.sigma_clock_sq < 25.0,
        "Linear tempo drift must not inflate clock variance, got {}",
        wk.sigma_clock_sq
    );
}

#[test]
fn test_benjamini_yekutieli_fdr_control() {
    let p_vals = [0.001, 0.004, 0.015, 0.08, 0.45, 0.90];
    let rejections = benjamini_yekutieli_fdr(&p_vals, 0.05);
    assert_eq!(rejections.len(), 6);
    assert!(rejections[0]);
    assert!(!rejections[5]);
}

#[test]
fn test_benjamini_yekutieli_q_values_monotonicity() {
    let p_vals = [0.001, 0.004, 0.015, 0.08, 0.45, 0.90];
    let q_vals = benjamini_yekutieli_q_values(&p_vals);
    assert_eq!(q_vals.len(), 6);
    for i in 0..q_vals.len() - 1 {
        assert!(
            q_vals[i] <= q_vals[i + 1] + 1e-12,
            "BY q-values must be monotonic: q[{}] = {} > q[{}] = {}",
            i,
            q_vals[i],
            i + 1,
            q_vals[i + 1]
        );
    }
    let rejections = benjamini_yekutieli_fdr(&p_vals, 0.05);
    for (rej, q) in rejections.iter().zip(&q_vals) {
        if *rej {
            assert!(*q <= 0.05 + 1e-6);
        }
    }
}

#[test]
fn test_romano_wolf_stepdown_fwer_control() {
    let test_stats = [4.5, 3.8, 1.2, 0.4];
    let boot_stats = vec![
        vec![2.1, 1.8, 1.1, 0.5],
        vec![1.9, 2.2, 0.9, 0.6],
        vec![2.4, 2.0, 1.3, 0.4],
        vec![2.0, 1.7, 1.0, 0.7],
        vec![2.3, 2.1, 1.2, 0.3],
    ];
    let rejections = romano_wolf_stepdown_fwer(&test_stats, &boot_stats, 0.05);
    assert_eq!(rejections.len(), 4);
    assert!(rejections[0]);
    assert!(rejections[1]);
    assert!(!rejections[3]);
}

#[test]
fn test_romano_wolf_centered_rejects_signal_without_null_bias_and_uses_b_plus_1() {
    // Signal on H0 (obs = 5.0), pure null on H1 (obs = 0.2), raw bootstrap draws centered around obs
    let obs = [5.0, 0.2];
    let raw_draws: Vec<Vec<f64>> = (0..39)
        .map(|i| {
            let jitter = ((i % 5) as f64 - 2.0) * 0.25;
            vec![5.0 + jitter, 0.2 + jitter]
        })
        .collect();
    let rej = romano_wolf_stepdown_centered(&obs, &raw_draws, 0.05);
    assert_eq!(rej, vec![true, false]);

    // Finite-sample (B+1) bound: with B=19 and alpha=0.05, critical index is max draw (idx 18),
    // so an observed stat equal to the max null draw is NOT rejected (1/20 = 0.05 exact).
    let b19_null: Vec<Vec<f64>> = (1..=19).map(|k| vec![k as f64]).collect();
    assert_eq!(
        romano_wolf_stepdown_fwer(&[19.0], &b19_null, 0.05),
        vec![false]
    );
    assert_eq!(
        romano_wolf_stepdown_fwer(&[19.1], &b19_null, 0.05),
        vec![true]
    );
}

#[test]
fn test_granger_causality_detects_causal_flow() {
    let n = 100;
    let mut x = vec![0.0f64; n];
    let mut y = vec![0.0f64; n];

    // Construct synthetic AR(1) causal system: Y_t = 0.5 * Y_{t-1} + 0.8 * X_{t-1} + noise
    for t in 1..n {
        x[t] = 0.4 * x[t - 1] + ((t * 7919) % 100) as f64 / 100.0 - 0.5;
        y[t] = 0.3 * y[t - 1] + 0.85 * x[t - 1] + ((t * 3571) % 100) as f64 / 200.0 - 0.25;
    }

    let result = test_granger_causality(&x, &y, 1).expect("Granger test should run");
    assert!(
        result.is_significant,
        "X must Granger-cause Y with high significance"
    );
    assert!(
        result.f_statistic > 10.0,
        "F-statistic must exceed critical threshold"
    );
    assert!(result.rss_unrestricted < result.rss_restricted);

    // Arrow-of-time falsification oracle: reversing both series must NOT show reverse causal flow
    let x_rev: Vec<f64> = x.iter().copied().rev().collect();
    let y_rev: Vec<f64> = y.iter().copied().rev().collect();
    let rev_res = test_granger_causality(&x_rev, &y_rev, 1).expect("Reversed test should run");
    assert!(
        rev_res.f_statistic < result.f_statistic * 0.25,
        "Time-reversed F={} should collapse vs forward F={}",
        rev_res.f_statistic,
        result.f_statistic
    );
}

#[test]
fn test_granger_causality_gap_aware_single_nan_survivability() {
    let n = 80;
    let mut x = vec![0.0f64; n];
    let mut y = vec![0.0f64; n];
    for t in 1..n {
        x[t] = 0.4 * x[t - 1] + ((t * 7919) % 100) as f64 / 100.0 - 0.5;
        y[t] = 0.3 * y[t - 1] + 0.85 * x[t - 1] + ((t * 3571) % 100) as f64 / 200.0 - 0.25;
    }
    x[25] = f64::NAN;
    let result = test_granger_causality(&x, &y, 1).expect("Gap-aware Granger test should recover");
    assert!(result.is_significant);
}

#[test]
fn test_granger_causality_rejects_independent_noise() {
    let n = 100;
    let mut x = vec![0.0f64; n];
    let mut y = vec![0.0f64; n];

    for t in 0..n {
        x[t] = ((t * 7919) % 100) as f64 / 100.0 - 0.5;
        y[t] = ((t * 1337) % 100) as f64 / 100.0 - 0.5;
    }

    let result = test_granger_causality(&x, &y, 1).expect("Granger test should run");
    assert!(
        !result.is_significant,
        "Independent noise must not be Granger causal"
    );
}

#[test]
fn test_stationary_block_bootstrap_preserves_autocorrelation() {
    let data: Vec<f64> = (0..50).map(|i| (i as f64 * 0.1).sin()).collect();
    let samples = stationary_block_bootstrap(&data, 50, 0.25, 42);
    assert_eq!(samples.len(), 50);
    assert_eq!(samples[0].len(), 50);

    let gapped = [1.0, f64::NAN, 2.0, 3.0, f64::INFINITY, 4.0];
    let gapped_samples = stationary_block_bootstrap(&gapped, 10, 0.25, 42);
    assert_eq!(gapped_samples.len(), 10);
    assert_eq!(gapped_samples[0].len(), 4);
    assert!(gapped_samples.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn test_kalman_state_space_recovers_lambda() {
    let true_lambda = 0.75;
    let mut kf = LatentSensitivityKalmanFilter::new(0.30, 0.001, 0.05);

    for step in 1..=40 {
        let eps = if step % 2 == 0 { 1.5 } else { -1.0 };
        let measurement = true_lambda * eps + 0.01;
        kf.step(eps, measurement);
    }

    assert!(
        (kf.state_lambda - true_lambda).abs() < 0.08,
        "Kalman filter should converge near true lambda 0.75, got {}",
        kf.state_lambda
    );
}

#[test]
fn test_granger_causality_rejects_non_finite() {
    let x = vec![1.0, f64::NAN, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let y = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    assert!(test_granger_causality(&x, &y, 2).is_none());
}

#[test]
fn test_kalman_non_finite_and_zero_shock_stable() {
    let mut kf = LatentSensitivityKalmanFilter::new(0.60, 0.005, 0.02);
    let lambda_before = kf.state_lambda;
    kf.step(f64::NAN, 1.0);
    assert_eq!(kf.state_lambda, lambda_before);

    let cov_before = kf.covariance;
    kf.step(0.0, 0.0);
    assert!(
        kf.covariance >= cov_before,
        "Covariance must accumulate Q on zero shock"
    );
    assert!(kf.covariance.is_finite());
}

#[test]
fn test_personal_calibration_profile_cohort_rules() {
    let p1 = PersonalCalibrationProfile::for_cohort("participant-01", 1);
    assert_eq!(p1.cohort_stage, 1);
    assert!(p1.s_channel_eligible);
    assert_eq!(p1.fnirs_hbo2_baseline_umol, 2.50);
    assert_eq!(p1.sleeping_wrist_temp_baseline_c, 36.40);

    let p3 = PersonalCalibrationProfile::for_cohort("participant-03", 3);
    assert_eq!(p3.cohort_stage, 3);
    assert!(p3.s_channel_eligible);

    let p4 = PersonalCalibrationProfile::for_cohort("participant-04", 4);
    assert_eq!(p4.cohort_stage, 4);
    assert!(!p4.s_channel_eligible);
}

#[test]
fn test_kalman_filter_degenerate_noise_handling() {
    let mut kf = LatentSensitivityKalmanFilter::new(f64::NAN, -1.0, 0.0);
    assert!(kf.state_lambda.is_finite());
    assert_eq!(kf.state_lambda, 0.618);
    assert!(kf.q_process > 0.0);
    assert!(kf.r_measure > 0.0);

    let lambda = kf.step(1.0, 0.62);
    assert!(lambda.is_finite());
}

#[test]
fn test_f_distribution_p_value_matches_exact_textbook_quantiles() {
    let p1 = f_distribution_p_value(4.96460, 1.0, 10.0);
    assert!((p1 - 0.05).abs() < 1e-4, "got {p1}");

    let p2 = f_distribution_p_value(3.49283, 2.0, 20.0);
    assert!((p2 - 0.05).abs() < 1e-4, "got {p2}");

    let p3 = f_distribution_p_value(4.75706, 3.0, 6.0);
    assert!((p3 - 0.05).abs() < 1e-4, "got {p3}");

    assert_eq!(f_distribution_p_value(0.0, 2.0, 10.0), 1.0);
    assert_eq!(f_distribution_p_value(-2.5, 2.0, 10.0), 1.0);
    assert_eq!(f_distribution_p_value(f64::NAN, 2.0, 10.0), 1.0);
}

#[test]
fn test_f_distribution_closed_form_and_extreme_tails() {
    let exact_nu10_f5 = (1.0 + 2.0 * 5.0 / 10.0f64).powf(-5.0);
    let p_num1 = f_distribution_p_value(5.0, 2.0, 10.0);
    assert!((p_num1 - exact_nu10_f5).abs() < 1e-6);

    let exact_nu4_f3 = (1.0 + 2.0 * 3.0 / 4.0f64).powf(-2.0);
    let p_num2 = f_distribution_p_value(3.0, 2.0, 4.0);
    assert!((p_num2 - exact_nu4_f3).abs() < 1e-6);

    let p_tail = f_distribution_p_value(50.0, 1.0, 3.0);
    assert!(p_tail.is_finite());
    assert!(p_tail > 0.0 && p_tail < 0.01);
}

#[test]
fn test_granger_causality_constant_x_returns_non_significant_zero_f_stat() {
    let n = 50;
    let x = vec![42.0; n];
    let y: Vec<f64> = (0..n).map(|i| (i as f64) * 0.5).collect();

    let res = test_granger_causality(&x, &y, 1).expect("Test should complete without error");
    assert_eq!(res.f_statistic, 0.0);
    assert_eq!(res.p_value, 1.0);
    assert!(!res.is_significant);
}

#[test]
fn test_personal_calibration_from_observations() {
    let obs = CalibrationObservations {
        hrv_rmssd_samples: vec![45.0, 52.0, 55.0, 48.0, 999.0],
        faa_samples: vec![0.08, 0.12, 0.10],
        glucose_samples: vec![88.0, 92.0, 94.0],
        fnirs_hbo2_samples: vec![2.8, 3.2, 3.0],
        sleeping_wrist_temp_samples: vec![36.50, 36.60],
        financial_depletion_pairs: vec![(1.0, 0.5), (2.0, 1.0), (3.0, 1.5)],
        lambda_samples: vec![0.70, 0.80],
    };

    let profile = PersonalCalibrationProfile::calibrate_from_observations("user-test-477", 2, &obs);
    assert_eq!(profile.user_id, "user-test-477");
    assert_eq!(profile.cohort_stage, 2);
    assert!(profile.s_channel_eligible);
    assert_eq!(profile.hrv_rmssd_baseline_ms, 52.0);
    assert!((profile.faa_baseline - 0.10).abs() < 1e-4);
    assert_eq!(profile.glucose_baseline_mgdl, 92.0);
    assert!((profile.fnirs_hbo2_baseline_umol - 3.00).abs() < 1e-4);
    assert!((profile.sleeping_wrist_temp_baseline_c - 36.55).abs() < 1e-4);
    assert!((profile.financial_depletion_slope - 0.50).abs() < 1e-4);
    assert!((profile.lambda_mean - 0.75).abs() < 1e-4);

    let empty_obs = CalibrationObservations::default();
    let fallback =
        PersonalCalibrationProfile::calibrate_from_observations("user-fallback", 4, &empty_obs);
    assert_eq!(fallback.cohort_stage, 4);
    assert!(!fallback.s_channel_eligible);
    assert_eq!(fallback.hrv_rmssd_baseline_ms, 48.0);
    assert_eq!(fallback.financial_depletion_slope, 0.42);
}

#[test]
fn test_granger_common_sample_bic_and_bootstrap_gap_preservation() {
    let n = 90;
    let mut x = vec![0.0f64; n];
    let mut y = vec![0.0f64; n];
    for t in 1..n {
        x[t] = 0.4 * x[t - 1] + ((t * 7919) % 100) as f64 / 100.0 - 0.5;
        y[t] = 0.3 * y[t - 1] + 0.85 * x[t - 1] + ((t * 3571) % 100) as f64 / 200.0 - 0.25;
    }
    x[20] = f64::NAN;
    x[45] = f64::NAN;
    let res = test_granger_causality(&x, &y, 3).expect("multi-lag Granger with gaps");
    assert!(res.is_significant);

    let series = vec![10.0, 11.0, f64::NAN, 90.0, 91.0];
    let reps = stationary_block_bootstrap(&series, 10, 0.5, 42);
    assert_eq!(reps.len(), 10);
    assert!(reps
        .iter()
        .all(|r| r.len() == 4 && r.iter().all(|v| v.is_finite())));
}

#[test]
fn test_fit_ols_householder_qr_ill_conditioned_accuracy() {
    let eps = 1e-7;
    let x_mat = vec![vec![1.0, 1.0], vec![eps, 0.0], vec![0.0, eps]];
    let y = vec![2.0, eps, eps];
    let fit = fit_ols(&y, &x_mat).expect("QR handles eps=1e-7 without normal-eq squaring");
    assert!((fit.params[0] - 1.0).abs() < 1e-4, "b0={}", fit.params[0]);
    assert!((fit.params[1] - 1.0).abs() < 1e-4, "b1={}", fit.params[1]);
    assert!(fit.rss < 1e-12, "rss={}", fit.rss);
}

#[test]
fn test_stationary_block_bootstrap_preserves_expected_block_length_across_nan_gaps() {
    // Two 4-element contiguous segments separated by NaN. Each element has a unique integer ID.
    let data = [
        100.0,
        101.0,
        102.0,
        103.0,
        f64::NAN,
        200.0,
        201.0,
        202.0,
        203.0,
    ];
    let p_geom = 0.25; // Theoretical expected block length = 1 / 0.25 = 4.0
    let reps = stationary_block_bootstrap(&data, 1200, p_geom, 777);
    let mut contiguous_transitions = 0usize;
    let mut total_transitions = 0usize;
    for rep in &reps {
        for win in rep.windows(2) {
            total_transitions += 1;
            let diff = win[1] - win[0];
            if (diff - 1.0).abs() < 1e-9 || (diff + 3.0).abs() < 1e-9 {
                contiguous_transitions += 1;
            }
        }
    }
    let empirical_cont_prob = (contiguous_transitions as f64) / (total_transitions as f64);
    let empirical_mean_block = 1.0 / (1.0 - empirical_cont_prob).max(1e-6);
    assert!(
        (empirical_mean_block - 4.0).abs() < 0.6,
        "Expected Politis-Romano mean block length ~4.0, got {empirical_mean_block:.3}"
    );
}

#[test]
fn test_granger_collinear_series_uses_symmetric_ridge_estimator() {
    let n = 80;
    let y: Vec<f64> = (0..n)
        .map(|t| (t as f64 * 0.2).sin() + 0.01 * (t as f64))
        .collect();
    // Exact collinear series X == Y triggers QR failure on unrestricted model (H1)
    let x = y.clone();
    let res = test_granger_causality(&x, &y, 2).expect("collinear series evaluates symmetrically");
    assert!(
        res.rss_unrestricted <= res.rss_restricted + 1e-12,
        "Nested RSS monotonicity violated under Ridge symmetry: {} > {}",
        res.rss_unrestricted,
        res.rss_restricted
    );
    assert!(
        !res.is_significant,
        "Collinear X == Y must not falsely trigger Granger causality"
    );
    assert!(res.f_statistic < 1e-3, "got F={}", res.f_statistic);
}

#[test]
fn test_romano_wolf_zero_null_fwer_and_kalman_boundary_covariance() {
    // 1. Degenerate zero-signal null: 0.0 must NEVER be falsely rejected
    let zero_stats = [0.0; 5];
    let zero_boots = vec![vec![0.0; 5]; 200];
    let zero_rej = romano_wolf_stepdown_fwer(&zero_stats, &zero_boots, 0.05);
    assert!(
        zero_rej.iter().all(|&r| !r),
        "Romano-Wolf must never reject zero null statistics: {:?}",
        zero_rej
    );

    // 2. Empirical Monte Carlo FWER <= alpha under independent Gaussian null
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    let mut rng = StdRng::seed_from_u64(1337);
    let mut sample_n = || -> f64 {
        let u1: f64 = rng.gen_range(f64::MIN_POSITIVE..1.0);
        let u2: f64 = rng.gen_range(0.0..(2.0 * std::f64::consts::PI));
        (-2.0 * u1.ln()).sqrt() * u2.cos()
    };
    let boot_null: Vec<Vec<f64>> = (0..300)
        .map(|_| (0..4).map(|_| sample_n()).collect())
        .collect();
    let trials = 300;
    let mut any_false_rejections = 0usize;
    for _ in 0..trials {
        let stats: Vec<f64> = (0..4).map(|_| sample_n()).collect();
        let rej = romano_wolf_stepdown_fwer(&stats, &boot_null, 0.05);
        if rej.iter().any(|&r| r) {
            any_false_rejections += 1;
        }
    }
    let fwer = (any_false_rejections as f64) / (trials as f64);
    assert!(
        fwer <= 0.10,
        "Empirical Romano-Wolf null FWER should be controlled near 0.05, got {fwer:.3}"
    );

    // 3. Constrained Kalman filter at upper bound 1.50 must not artificially collapse covariance
    let mut kf = LatentSensitivityKalmanFilter::new(1.50, 0.01, 0.05);
    let cov_before = kf.covariance;
    kf.step(2.0, 10.0); // pushes lambda above 1.50 -> saturated at 1.50
    assert_eq!(kf.state_lambda, 1.50);
    assert!(
        kf.covariance >= cov_before,
        "Saturated boundary step must not collapse covariance ({} < {})",
        kf.covariance,
        cov_before
    );
}

#[test]
fn test_granger_causality_strict_affine_and_scale_invariance() {
    let n = 100;
    let mut x = vec![0.0f64; n];
    let mut y = vec![0.0f64; n];
    for t in 1..n {
        x[t] = 0.4 * x[t - 1] + ((t * 7919) % 100) as f64 / 100.0 - 0.5;
        y[t] = 0.3 * y[t - 1] + 0.85 * x[t - 1] + ((t * 3571) % 100) as f64 / 200.0 - 0.25;
    }
    let baseline = test_granger_causality(&x, &y, 2).expect("baseline Granger succeeds");

    for &scale in &[1e-7_f64, 1e-6, 1e-3, 1e3, 1e6, 1e7] {
        let offset_x = 12.5 * scale;
        let offset_y = -4.25 * scale;
        let xs: Vec<f64> = x.iter().map(|&v| v * scale + offset_x).collect();
        let ys: Vec<f64> = y.iter().map(|&v| v * scale + offset_y).collect();
        let res = test_granger_causality(&xs, &ys, 2)
            .unwrap_or_else(|| panic!("Granger failed at scale {scale}"));
        assert_eq!(res.lag_order, baseline.lag_order);
        assert!(
            (res.f_statistic - baseline.f_statistic).abs() < 1e-6 * baseline.f_statistic.max(1.0),
            "Scale {scale} broke F-stat invariance: {} vs {}",
            res.f_statistic,
            baseline.f_statistic
        );
        assert!(
            (res.p_value - baseline.p_value).abs() < 1e-8,
            "Scale {scale} broke p-value invariance: {} vs {}",
            res.p_value,
            baseline.p_value
        );
    }
}

#[test]
fn test_toda_yamamoto_granger_controls_random_walk_null_and_recovers_lag3() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next_norm = || -> f64 {
        let mut u = [0.0_f64; 2];
        for s in &mut u {
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            *s = ((((z ^ (z >> 31)) >> 11) as f64) / ((1u64 << 53) as f64))
                .clamp(1e-12, 1.0 - 1e-12);
        }
        (-2.0 * u[0].ln()).sqrt() * (2.0 * std::f64::consts::PI * u[1]).cos()
    };

    let mut fp = 0usize;
    let trials = 200usize;
    for _ in 0..trials {
        let mut x = vec![0.0; 100];
        let mut y = vec![0.0; 100];
        for t in 1..100 {
            x[t] = x[t - 1] + next_norm();
            y[t] = y[t - 1] + next_norm();
        }
        if test_granger_causality(&x, &y, 5).is_some_and(|r| r.is_significant) {
            fp += 1;
        }
    }
    let fpr = (fp as f64) / (trials as f64);
    assert!(
        fpr <= 0.11,
        "Toda-Yamamoto random-walk FPR inflated: {fpr:.3}"
    );

    let x: Vec<f64> = (0..120).map(|_| next_norm()).collect();
    let mut y = vec![0.0; 120];
    for t in 3..120 {
        y[t] = 0.75 * x[t - 3] + 0.4 * next_norm();
    }
    let res = test_granger_causality(&x, &y, 5).expect("lag-3 granger");
    assert!(
        res.is_significant,
        "Delayed lag-3 driver must remain significant"
    );

    // Outlier-spike invariance on I(1) random walks: a 1e4 spike shrinks spread-normalized
    // innovations without disabling Toda-Yamamoto I(1) lag augmentation.
    let mut spike_fp = 0usize;
    for _ in 0..trials {
        let mut x = vec![0.0; 100];
        let mut y = vec![0.0; 100];
        for t in 1..100 {
            x[t] = x[t - 1] + next_norm();
            y[t] = y[t - 1] + next_norm();
        }
        y[50] += 1e4;
        if test_granger_causality(&x, &y, 5).is_some_and(|r| r.is_significant) {
            spike_fp += 1;
        }
    }
    let spike_fpr = (spike_fp as f64) / (trials as f64);
    assert!(
        spike_fpr <= 0.11,
        "Toda-Yamamoto random-walk FPR with 1e4 spike inflated: {spike_fpr:.3}"
    );
}
