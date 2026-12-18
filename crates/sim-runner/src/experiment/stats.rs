//! Statistics and correlation utilities for experiments

fn pearson_from_clean_f32(clean: &[(f32, f32)]) -> f32 {
    if clean.len() < 2 {
        return 0.0;
    }
    let n = clean.len() as f64;
    let mean_x = clean.iter().map(|&(x, _)| f64::from(x)).sum::<f64>() / n;
    let mean_y = clean.iter().map(|&(_, y)| f64::from(y)).sum::<f64>() / n;
    let sx = clean
        .iter()
        .map(|&(x, _)| (f64::from(x) - mean_x).abs())
        .fold(0.0_f64, f64::max);
    let sy = clean
        .iter()
        .map(|&(_, y)| (f64::from(y) - mean_y).abs())
        .fold(0.0_f64, f64::max);
    let max_x = clean
        .iter()
        .map(|&(x, _)| f64::from(x).abs())
        .fold(0.0_f64, f64::max);
    let max_y = clean
        .iter()
        .map(|&(_, y)| f64::from(y).abs())
        .fold(0.0_f64, f64::max);
    if !sx.is_finite()
        || !sy.is_finite()
        || sx == 0.0
        || sy == 0.0
        || sx <= max_x * f64::from(f32::EPSILON) * 8.0
        || sy <= max_y * f64::from(f32::EPSILON) * 8.0
    {
        return 0.0;
    }

    let mut num = 0.0_f64;
    let mut denom_x = 0.0_f64;
    let mut denom_y = 0.0_f64;
    for &(x, y) in clean {
        let dx = (f64::from(x) - mean_x) / sx;
        let dy = (f64::from(y) - mean_y) / sy;
        num += dx * dy;
        denom_x += dx * dx;
        denom_y += dy * dy;
    }
    let denom = (denom_x * denom_y).sqrt();
    if denom > 0.0 && denom.is_finite() {
        ((num / denom) as f32).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) fn compute_correlation(data: &[(f32, f32)]) -> f32 {
    let clean: Vec<(f32, f32)> = data
        .iter()
        .copied()
        .filter(|&(x, y)| x.is_finite() && y.is_finite())
        .collect();
    pearson_from_clean_f32(&clean)
}

/// Compute Pearson correlation between two vectors
pub(crate) fn compute_correlation_single(x: &[f32], y: &[f32]) -> f32 {
    if x.len() != y.len() || x.len() < 2 {
        return 0.0;
    }

    let clean: Vec<(f32, f32)> = x
        .iter()
        .zip(y.iter())
        .filter(|&(&xi, &yi)| xi.is_finite() && yi.is_finite())
        .map(|(&xi, &yi)| (xi, yi))
        .collect();
    pearson_from_clean_f32(&clean)
}

/// Compute R² coefficient of determination
/// # Errors
///
/// Returns an error if the operation fails.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn compute_r2(actual: &[f32], predicted: &[f32]) -> Option<f32> {
    if actual.len() != predicted.len() || actual.is_empty() {
        return None;
    }

    let clean: Vec<(f64, f64)> = actual
        .iter()
        .zip(predicted.iter())
        .filter(|&(&a, &p)| a.is_finite() && p.is_finite())
        .map(|(&a, &p)| (f64::from(a), f64::from(p)))
        .collect();

    if clean.is_empty() {
        return None;
    }
    compute_r2_clean_f64(&clean).map(|v| (v as f32).clamp(-f32::MAX, 1.0))
}

pub(crate) const fn quadrant_to_f64(quad: sim_core::agent::CulturalQuadrant) -> f64 {
    match quad {
        sim_core::agent::CulturalQuadrant::HighBondHighTrust => 1.0,
        sim_core::agent::CulturalQuadrant::HighBondLowTrust => 2.0,
        sim_core::agent::CulturalQuadrant::LowBondHighTrust => 3.0,
        sim_core::agent::CulturalQuadrant::LowBondLowTrust => 4.0,
    }
}

fn compute_r2_clean_f64(clean: &[(f64, f64)]) -> Option<f64> {
    let n = clean.len() as f64;
    let mean_actual = clean.iter().map(|(a, _)| a).sum::<f64>() / n;
    let t_abs = clean.iter().map(|(a, _)| a.abs()).fold(0.0_f64, f64::max);
    let t_scale = clean
        .iter()
        .map(|(a, _)| (a - mean_actual).abs())
        .fold(0.0_f64, f64::max);
    let r_scale = clean
        .iter()
        .map(|(a, p)| (a - p).abs())
        .fold(0.0_f64, f64::max);
    let const_tol = t_abs * f64::EPSILON * 16.0;

    if !t_scale.is_finite() || t_scale == 0.0 || t_scale <= const_tol {
        if r_scale.is_finite() && (r_scale == 0.0 || r_scale <= const_tol) {
            return Some(1.0);
        }
        return Some(0.0);
    }
    if !r_scale.is_finite() {
        return Some(0.0);
    }
    if r_scale == 0.0 {
        return Some(1.0);
    }

    let ss_tot_norm: f64 = clean
        .iter()
        .map(|(a, _)| ((a - mean_actual) / t_scale).powi(2))
        .sum();
    let ss_res_norm: f64 = clean.iter().map(|(a, p)| ((a - p) / r_scale).powi(2)).sum();
    if !ss_tot_norm.is_finite() || ss_tot_norm <= 0.0 || !ss_res_norm.is_finite() {
        return Some(0.0);
    }
    let scale_ratio = r_scale / t_scale;
    if !scale_ratio.is_finite() {
        return Some(-f64::MAX);
    }
    let ratio = scale_ratio * scale_ratio * (ss_res_norm / ss_tot_norm);
    if !ratio.is_finite() {
        Some(-f64::MAX)
    } else {
        Some((1.0 - ratio).min(1.0))
    }
}

pub(crate) fn compute_r2_f64(actual: &[f64], predicted: &[f64]) -> Option<f64> {
    // TAG: surface=simulation owner=research-team rule=SIM-001
    if actual.len() != predicted.len() || actual.is_empty() {
        return None;
    }

    let clean: Vec<(f64, f64)> = actual
        .iter()
        .zip(predicted.iter())
        .filter(|&(&a, &p)| a.is_finite() && p.is_finite())
        .map(|(&a, &p)| (a, p))
        .collect();

    if clean.is_empty() {
        return None;
    }
    compute_r2_clean_f64(&clean)
}

pub(crate) fn mean_f32(values: &[f32]) -> f32 {
    let clean: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if clean.is_empty() {
        return 0.0;
    }
    let scale = clean.iter().map(|v| v.abs()).fold(0.0_f32, f32::max);
    if scale == 0.0 || !scale.is_finite() {
        return 0.0;
    }
    let norm_mean = clean.iter().map(|&v| f64::from(v / scale)).sum::<f64>() / clean.len() as f64;
    (norm_mean * f64::from(scale)) as f32
}

pub(crate) fn std_f32(values: &[f32]) -> f32 {
    let clean: Vec<f64> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .map(f64::from)
        .collect();
    if clean.len() < 2 {
        return 0.0;
    }
    let mean = clean.iter().sum::<f64>() / clean.len() as f64;
    let scale = clean
        .iter()
        .map(|&v| (v - mean).abs())
        .fold(0.0_f64, f64::max);
    if scale == 0.0 || !scale.is_finite() {
        return 0.0;
    }
    let denom = (clean.len() - 1) as f64;
    let var_norm = clean
        .iter()
        .map(|&v| ((v - mean) / scale).powi(2))
        .sum::<f64>()
        / denom;
    if var_norm > 0.0 && var_norm.is_finite() {
        (var_norm.sqrt() * scale) as f32
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_std_f32_bessel_correction() {
        let vals = vec![2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
        // Mean = 5.0, sum of squares = 9 + 1 + 1 + 1 + 0 + 0 + 4 + 16 = 32
        // Sample variance = 32 / 7 ≈ 4.5714 => sample SD ≈ 2.138
        let s = std_f32(&vals);
        assert!((s - (32.0f32 / 7.0).sqrt()).abs() < 1e-5);
    }

    #[test]
    fn test_compute_r2_constant_actual() {
        let actual = vec![5.0, 5.0, 5.0];
        let predicted_match = vec![5.0, 5.0, 5.0];
        assert_eq!(compute_r2(&actual, &predicted_match), Some(1.0));

        let predicted_diff = vec![1.0, 2.0, 3.0];
        assert_eq!(compute_r2(&actual, &predicted_diff), Some(0.0));
    }

    #[test]
    fn test_stats_nan_and_inf_resilience() {
        let x = [1.0f32, 2.0, f32::NAN, 4.0, f32::INFINITY];
        let y = [2.0f32, 4.0, 6.0, 8.0, 10.0];
        let r = compute_correlation_single(&x, &y);
        assert!(
            (r - 1.0).abs() < 1e-5,
            "Expected 1.0 on clean pairs, got {r}"
        );

        let pairs = [(1.0f32, 2.0f32), (2.0, 4.0), (f32::NAN, 6.0), (4.0, 8.0)];
        let r_pairs = compute_correlation(&pairs);
        assert!((r_pairs - 1.0).abs() < 1e-5);

        let actual = [1.0f32, 2.0, 3.0];
        let predicted = [1.0f32, f32::NAN, 3.0];
        let r2 = compute_r2(&actual, &predicted);
        assert!(r2.is_some());
        let val = r2.unwrap();
        assert!(val.is_finite() && (0.0..=1.0).contains(&val));

        let m = mean_f32(&[1.0, f32::NAN, 3.0, f32::INFINITY]);
        assert_eq!(m, 2.0);
    }

    #[test]
    fn test_compute_r2_micro_scale_and_negative_out_of_sample() {
        let actual = [1.0e-8_f32, 2.0e-8, 3.0e-8];
        let zero_pred = [0.0_f32, 0.0, 0.0];
        let r2 = compute_r2(&actual, &zero_pred).unwrap();
        assert!(
            (r2 + 6.0).abs() < 1e-4,
            "micro-scale zero prediction must return honest R^2=-6.0, not 1.0; got {r2}"
        );

        let actual64 = [1.0e-9_f64, 2.0e-9, 3.0e-9];
        let zero_pred64 = [0.0_f64, 0.0, 0.0];
        let r2_64 = compute_r2_f64(&actual64, &zero_pred64).unwrap();
        assert!(
            (r2_64 + 6.0).abs() < 1e-9,
            "f64 micro-scale zero prediction must return honest R^2=-6.0; got {r2_64}"
        );
    }

    #[test]
    fn test_extreme_scale_r2_and_pearson_and_mean_std_f32() {
        let a_tiny = [1.0e-30_f32, 2.0e-30, 3.0e-30];
        let p_zero = [0.0_f32, 0.0, 0.0];
        let r2_tiny = compute_r2(&a_tiny, &p_zero).unwrap();
        assert!(
            (r2_tiny + 6.0).abs() < 1e-4,
            "1e-30 f32 zero prediction must return R^2=-6.0, not 1.0; got {r2_tiny}"
        );
        let r_tiny = compute_correlation_single(&a_tiny, &[2.0e-30_f32, 4.0e-30, 6.0e-30]);
        assert!((r_tiny - 1.0).abs() < 1e-5);
        assert!((mean_f32(&a_tiny) - 2.0e-30_f32).abs() < 1e-35);
        assert!((std_f32(&a_tiny) - 1.0e-30_f32).abs() < 1e-35);

        let a_tiny64 = [1.0e-180_f64, 2.0e-180, 3.0e-180];
        let p_zero64 = [0.0_f64, 0.0, 0.0];
        let r2_tiny64 = compute_r2_f64(&a_tiny64, &p_zero64).unwrap();
        assert!((r2_tiny64 + 6.0).abs() < 1e-9);
    }
}
