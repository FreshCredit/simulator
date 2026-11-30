//! OLS Householder QR estimation and Bivariate Granger Causality testing.

use super::math::f_distribution_p_value;
use serde::{Deserialize, Serialize};

/// Result of a bivariate Granger Causality test
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrangerCausalityResult {
    /// Optimal lag order p selected by BIC
    pub lag_order: usize,
    /// F-statistic for H0: X does not Granger-cause Y
    pub f_statistic: f64,
    /// Asymptotic p-value from F(p, T - 2p - 1) distribution
    pub p_value: f64,
    /// Restricted sum of squared residuals (Y on past Y only)
    pub rss_restricted: f64,
    /// Unrestricted sum of squared residuals (Y on past Y and past X)
    pub rss_unrestricted: f64,
    /// Whether causality is statistically significant at alpha = 0.05
    pub is_significant: bool,
}

/// Ordinary Least Squares parameter estimates and residual sum of squares
pub(super) struct OlsFit {
    #[allow(dead_code)]
    pub(super) params: Vec<f64>,
    pub(super) rss: f64,
}

#[allow(clippy::needless_range_loop)]
fn solve_linear_system(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for i in 0..n {
        let mut max_row = i;
        for k in (i + 1)..n {
            if a[k][i].abs() > a[max_row][i].abs() {
                max_row = k;
            }
        }
        if a[max_row][i].abs() < 1e-12 {
            return None;
        }
        a.swap(i, max_row);
        b.swap(i, max_row);

        let pivot = a[i][i];
        if !pivot.is_finite() || pivot.abs() < 1e-12 {
            return None;
        }
        for k in i..n {
            a[i][k] /= pivot;
        }
        b[i] /= pivot;

        for k in 0..n {
            if k != i {
                let factor = a[k][i];
                for j in i..n {
                    a[k][j] -= factor * a[i][j];
                }
                b[k] -= factor * b[i];
            }
        }
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

#[allow(clippy::needless_range_loop)]
fn apply_householder_column(
    r_mat: &mut [Vec<f64>],
    qty: &mut [f64],
    col: usize,
    t: usize,
    k: usize,
) -> Option<()> {
    debug_assert!(col < k && col < t, "column within matrix dimensions");
    let mut norm_sq = 0.0;
    for row in col..t {
        norm_sq += r_mat[row][col] * r_mat[row][col];
    }
    let norm = norm_sq.sqrt();
    if !norm.is_finite() || norm < 1e-12 {
        return None;
    }
    let sign = if r_mat[col][col] >= 0.0 { 1.0 } else { -1.0 };
    let u0 = r_mat[col][col] + sign * norm;
    let mut v = vec![0.0; t - col];
    v[0] = 1.0;
    for row in (col + 1)..t {
        v[row - col] = r_mat[row][col] / u0;
    }
    let v_norm_sq: f64 = v.iter().map(|&x| x * x).sum();
    let beta = 2.0 / v_norm_sq;
    for j in col..k {
        let mut dot = 0.0;
        for idx in 0..v.len() {
            dot += v[idx] * r_mat[col + idx][j];
        }
        for idx in 0..v.len() {
            r_mat[col + idx][j] -= beta * v[idx] * dot;
        }
    }
    let mut dot_y = 0.0;
    for idx in 0..v.len() {
        dot_y += v[idx] * qty[col + idx];
    }
    for idx in 0..v.len() {
        qty[col + idx] -= beta * v[idx] * dot_y;
    }
    Some(())
}

#[allow(clippy::needless_range_loop)]
fn fit_ols_qr(y: &[f64], x_mat: &[Vec<f64>]) -> Option<Vec<f64>> {
    let t = y.len();
    let k = x_mat[0].len();
    debug_assert!(k > 0, "design matrix has at least one column");
    if t < k || k == 0 {
        return None;
    }
    let mut r_mat: Vec<Vec<f64>> = x_mat.to_vec();
    let mut qty: Vec<f64> = y.to_vec();

    for col in 0..k {
        apply_householder_column(&mut r_mat, &mut qty, col, t, k)?;
    }

    let mut params = vec![0.0; k];
    for i in (0..k).rev() {
        let diag = r_mat[i][i];
        if !diag.is_finite() || diag.abs() < 1e-12 {
            return None;
        }
        let mut sum = qty[i];
        for j in (i + 1)..k {
            sum -= r_mat[i][j] * params[j];
        }
        params[i] = sum / diag;
    }
    params.iter().all(|p| p.is_finite()).then_some(params)
}

#[allow(clippy::needless_range_loop)]
fn fit_ols_ridge(y: &[f64], x_mat: &[Vec<f64>], t: usize, k: usize) -> Option<Vec<f64>> {
    let mut xtx = vec![vec![0.0f64; k]; k];
    let mut xty = vec![0.0f64; k];
    for i in 0..t {
        for r in 0..k {
            xty[r] += x_mat[i][r] * y[i];
            for c in 0..k {
                xtx[r][c] += x_mat[i][r] * x_mat[i][c];
            }
        }
    }
    let avg_diag = (0..k).map(|i| xtx[i][i]).sum::<f64>() / (k.max(1) as f64);
    let ridge_lambda = 1e-10 * avg_diag.max(1e-30);
    for (i, row) in xtx.iter_mut().enumerate().take(k) {
        row[i] += ridge_lambda;
    }
    solve_linear_system(xtx, xty)
}

fn eval_ols_rss(y: &[f64], x_mat: &[Vec<f64>], params: Vec<f64>) -> Option<OlsFit> {
    if !params.iter().all(|p| p.is_finite()) {
        return None;
    }
    let k = x_mat[0].len();
    let mut rss = 0.0;
    for i in 0..y.len() {
        let mut y_pred = 0.0;
        for c in 0..k {
            y_pred += x_mat[i][c] * params[c];
        }
        let res = y[i] - y_pred;
        rss += res * res;
    }
    (rss.is_finite() && rss >= 0.0).then_some(OlsFit { params, rss })
}

#[cfg(test)]
pub(super) fn fit_ols(y: &[f64], x_mat: &[Vec<f64>]) -> Option<OlsFit> {
    let t = y.len();
    if t == 0 || x_mat.is_empty() || t != x_mat.len() {
        return None;
    }
    let k = x_mat[0].len();
    let params = fit_ols_qr(y, x_mat).or_else(|| fit_ols_ridge(y, x_mat, t, k))?;
    eval_ols_rss(y, x_mat, params)
}

/// Fit nested restricted (H0) and unrestricted (H1) models using a strictly symmetric
/// solver objective: exact Householder QR for both if both are full rank, or symmetric
/// Ridge (`lambda = 1e-10`) for both if either design matrix is rank-deficient/collinear.
pub(super) fn fit_ols_pair(
    y: &[f64],
    x_restr: &[Vec<f64>],
    x_unrestr: &[Vec<f64>],
) -> Option<(OlsFit, OlsFit)> {
    let t = y.len();
    if t == 0 || x_restr.len() != t || x_unrestr.len() != t {
        return None;
    }
    let kr = x_restr[0].len();
    let ku = x_unrestr[0].len();
    if let (Some(pr), Some(pu)) = (fit_ols_qr(y, x_restr), fit_ols_qr(y, x_unrestr)) {
        return Some((
            eval_ols_rss(y, x_restr, pr)?,
            eval_ols_rss(y, x_unrestr, pu)?,
        ));
    }
    let pr_ridge = fit_ols_ridge(y, x_restr, t, kr)?;
    let pu_ridge = fit_ols_ridge(y, x_unrestr, t, ku)?;
    Some((
        eval_ols_rss(y, x_restr, pr_ridge)?,
        eval_ols_rss(y, x_unrestr, pu_ridge)?,
    ))
}

fn series_stats(series: &[f64], min_len: usize) -> Option<(f64, f64, f64)> {
    let finite: Vec<f64> = series.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.len() <= min_len {
        return None;
    }
    let (mn, mx, max_abs, sum) = finite.iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64, 0.0_f64),
        |(a, b, m, s), &v| (a.min(v), b.max(v), m.max(v.abs()), s + v),
    );
    let mean = sum / finite.len() as f64;
    Some((mean, mx - mn, max_abs))
}

fn build_lag_design_matrices(
    x: &[f64],
    y: &[f64],
    common_t: &[usize],
    p: usize,
) -> (Vec<f64>, Vec<Vec<f64>>, Vec<Vec<f64>>) {
    let mut y_dep = Vec::with_capacity(common_t.len());
    let mut x_restr = Vec::with_capacity(common_t.len());
    let mut x_unrestr = Vec::with_capacity(common_t.len());

    for &t in common_t {
        y_dep.push(y[t]);

        let mut row_r = Vec::with_capacity(1 + p);
        row_r.push(1.0);
        for lag in 1..=p {
            row_r.push(y[t - lag]);
        }
        x_restr.push(row_r);

        let mut row_u = Vec::with_capacity(1 + 2 * p);
        row_u.push(1.0);
        for lag in 1..=p {
            row_u.push(y[t - lag]);
        }
        for lag in 1..=p {
            row_u.push(x[t - lag]);
        }
        x_unrestr.push(row_u);
    }

    (y_dep, x_restr, x_unrestr)
}

type TyDesign = (Vec<f64>, Vec<Vec<f64>>, Vec<Vec<f64>>);

fn build_toda_yamamoto_design(x: &[f64], y: &[f64], p: usize) -> Option<TyDesign> {
    let aug = p + 1;
    let common_t: Vec<usize> = (aug..y.len().min(x.len()))
        .filter(|&t| {
            y[t].is_finite()
                && (1..=aug).all(|lag| y[t - lag].is_finite() && x[t - lag].is_finite())
        })
        .collect();
    if common_t.len() <= 2 * p + 6 {
        return None;
    }
    let mut y_dep = Vec::with_capacity(common_t.len());
    let mut x_restr = Vec::with_capacity(common_t.len());
    let mut x_unrestr = Vec::with_capacity(common_t.len());
    for &t in &common_t {
        y_dep.push(y[t]);
        let mut row_r = Vec::with_capacity(p + 3);
        row_r.push(1.0);
        for lag in 1..=aug {
            row_r.push(y[t - lag]);
        }
        row_r.push(x[t - aug]);
        x_restr.push(row_r.clone());
        let mut row_u = Vec::with_capacity(2 * p + 3);
        row_u.extend_from_slice(&row_r);
        for lag in 1..=p {
            row_u.push(x[t - lag]);
        }
        x_unrestr.push(row_u);
    }
    Some((y_dep, x_restr, x_unrestr))
}

fn eval_granger_f_test(
    x_norm: &[f64],
    y_norm: &[f64],
    p: usize,
    fit_r: &OlsFit,
    fit_u: &OlsFit,
    t_eff: usize,
    y_scale_sq: f64,
) -> Option<GrangerCausalityResult> {
    // Toda & Yamamoto (1995) d_max=1 lag-augmented Wald/F-test prevents spurious
    // Granger causality on persistent / I(1) random-walk physiological series while
    // preserving power on delayed-lag drivers.
    let (rss_r_norm, rss_u_norm, df2) =
        if let Some((ty_y, ty_r, ty_u)) = build_toda_yamamoto_design(x_norm, y_norm, p) {
            if let Some((ty_fit_r, ty_fit_u)) =
                fit_ols_pair(&ty_y, &ty_r, &ty_u).filter(|(r, _)| r.rss > 1e-8)
            {
                let d2 = (ty_y.len() - (2 * p + 3)) as f64;
                (ty_fit_r.rss, ty_fit_u.rss.min(ty_fit_r.rss), d2)
            } else {
                (
                    fit_r.rss,
                    fit_u.rss.min(fit_r.rss),
                    (t_eff - (2 * p + 1)) as f64,
                )
            }
        } else {
            (
                fit_r.rss,
                fit_u.rss.min(fit_r.rss),
                (t_eff - (2 * p + 1)) as f64,
            )
        };
    if df2 <= 0.0 {
        return None;
    }
    let df1 = p as f64;
    let rss_u = rss_u_norm * y_scale_sq;
    let rss_r = rss_r_norm * y_scale_sq;
    if rss_u_norm <= 1e-12 {
        return Some(if rss_r_norm > 1e-10 {
            GrangerCausalityResult {
                lag_order: p,
                f_statistic: 999.0,
                p_value: 0.0,
                rss_restricted: rss_r,
                rss_unrestricted: rss_u,
                is_significant: true,
            }
        } else {
            GrangerCausalityResult {
                lag_order: p,
                f_statistic: 0.0,
                p_value: 1.0,
                rss_restricted: rss_r,
                rss_unrestricted: rss_u.min(rss_r),
                is_significant: false,
            }
        });
    }
    let f_stat = (((rss_r_norm - rss_u_norm) / df1) / (rss_u_norm / df2)).max(0.0);
    let p_val = f_distribution_p_value(f_stat, df1, df2);
    Some(GrangerCausalityResult {
        lag_order: p,
        f_statistic: f_stat,
        p_value: p_val,
        rss_restricted: rss_r,
        rss_unrestricted: rss_u,
        is_significant: p_val < 0.05,
    })
}

/// Compute bivariate Granger Causality: does series X Granger-cause series Y?
#[must_use]
pub fn test_granger_causality(
    x: &[f64],
    y: &[f64],
    max_lag: usize,
) -> Option<GrangerCausalityResult> {
    let n = x.len();
    if n != y.len() || n <= 2 * max_lag + 2 || max_lag == 0 {
        return None;
    }

    let min_len = 2 * max_lag + 2;
    let (mean_x, spread_x, max_abs_x) = series_stats(x, min_len)?;
    let (mean_y, spread_y, max_abs_y) = series_stats(y, min_len)?;
    if !spread_y.is_finite() || spread_y <= 1e-12 * max_abs_y.max(f64::MIN_POSITIVE) {
        return None;
    }
    if !spread_x.is_finite() || spread_x <= 1e-12 * max_abs_x.max(f64::MIN_POSITIVE) {
        return Some(GrangerCausalityResult {
            lag_order: 1,
            f_statistic: 0.0,
            p_value: 1.0,
            rss_restricted: 0.0,
            rss_unrestricted: 0.0,
            is_significant: false,
        });
    }

    let common_t: Vec<usize> = (max_lag..n)
        .filter(|&t| {
            y[t].is_finite()
                && (1..=max_lag).all(|lag| y[t - lag].is_finite() && x[t - lag].is_finite())
        })
        .collect();
    if common_t.len() <= min_len {
        return None;
    }

    // Standardize X and Y by (mean, spread) so Householder QR, Ridge, BIC, and F-test
    // are strictly affine/scale-invariant across arbitrary physical magnitudes (e.g. 1e-7..1e7).
    let x_norm: Vec<f64> = x
        .iter()
        .map(|&v| {
            if v.is_finite() {
                (v - mean_x) / spread_x
            } else {
                v
            }
        })
        .collect();
    let y_norm: Vec<f64> = y
        .iter()
        .map(|&v| {
            if v.is_finite() {
                (v - mean_y) / spread_y
            } else {
                v
            }
        })
        .collect();

    let mut best: Option<(usize, f64, OlsFit, OlsFit, usize)> = None;
    for p in 1..=max_lag {
        let (y_dep, x_restr, x_unrestr) = build_lag_design_matrices(&x_norm, &y_norm, &common_t, p);
        let t_eff = y_dep.len();
        if t_eff <= 2 * p + 2 {
            continue;
        }
        let Some((fit_r, fit_u)) = fit_ols_pair(&y_dep, &x_restr, &x_unrestr) else {
            continue;
        };
        let num_params = (2 * p + 1) as f64;
        let bic = (t_eff as f64) * (fit_u.rss.max(1e-12) / t_eff as f64).ln()
            + num_params * (t_eff as f64).ln();

        if best.as_ref().is_none_or(|b| bic < b.1) {
            best = Some((p, bic, fit_r, fit_u, t_eff));
        }
    }

    let (p, _, fit_r, fit_u, best_t_eff) = best?;
    eval_granger_f_test(
        &x_norm,
        &y_norm,
        p,
        &fit_r,
        &fit_u,
        best_t_eff,
        spread_y * spread_y,
    )
}
