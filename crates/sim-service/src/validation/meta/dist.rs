// TAG: surface=simulation owner=research-team rule=SIM-001
//! Distribution math for meta-analysis (Normal, Student's t, Chi-square, Log-gamma)

/// Rational approximation for standard normal quantile
#[must_use]
pub fn normal_quantile(p: f64) -> f64 {
    if !p.is_finite() {
        return 0.0;
    }
    let p_clamped = p.clamp(1e-10, 1.0 - 1e-10);
    let q = if p_clamped < 0.5 {
        p_clamped
    } else {
        1.0 - p_clamped
    };
    let t = (-2.0 * q.ln()).sqrt();
    let c0 = 2.515517;
    let c1 = 0.802853;
    let c2 = 0.010328;
    let d1 = 1.432788;
    let d2 = 0.189269;
    let d3 = 0.001308;
    let z = t - ((c2 * t + c1) * t + c0) / (((d3 * t + d2) * t + d1) * t + 1.0);
    if p_clamped < 0.5 {
        -z
    } else {
        z
    }
}

/// Standard normal CDF
#[must_use]
pub fn normal_cdf(z: f64) -> f64 {
    if !z.is_finite() {
        return if z.is_sign_negative() { 0.0 } else { 1.0 };
    }
    let a1 = 0.254829592;
    let a2 = -0.284496736;
    let a3 = 1.421413741;
    let a4 = -1.453152027;
    let a5 = 1.061405429;
    let p = 0.3275911;

    let sign = if z < 0.0 { -1.0 } else { 1.0 };
    let x = z.abs() / std::f64::consts::SQRT_2;

    let t = 1.0 / (1.0 + p * x);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();

    0.5 * (1.0 + sign * y)
}

/// Critical z-value using rational approximation of inverse normal CDF
#[must_use]
pub fn z_critical(confidence: f64) -> f64 {
    if !confidence.is_finite() {
        return 1.95996;
    }
    let alpha = (1.0 - confidence).clamp(1e-10, 0.999);
    normal_quantile(1.0 - alpha / 2.0)
}

fn lentz_step(d: &mut f64, c: &mut f64, h: &mut f64, num: f64, add: f64) -> f64 {
    const FPMIN: f64 = 1e-300;
    *d = num * *d + add;
    if d.abs() < FPMIN {
        *d = FPMIN;
    }
    *c = add + num / *c;
    if c.abs() < FPMIN {
        *c = FPMIN;
    }
    *d = 1.0 / *d;
    let del = *d * *c;
    *h *= del;
    del
}

/// Regularized lower incomplete gamma function P(a, x) = γ(a, x) / Γ(a)
/// (Press et al., Numerical Recipes §6.2: series for x < a + 1, modified Lentz CF for x >= a + 1).
fn regularized_gamma_p(a: f64, x: f64) -> f64 {
    if !a.is_finite() || !x.is_finite() || a <= 0.0 || x <= 0.0 {
        return 0.0;
    }
    let ln_ga = log_gamma(a);
    if x < a + 1.0 {
        let (mut ap, mut del, mut sum) = (a, 1.0 / a, 1.0 / a);
        for _ in 0..400 {
            ap += 1.0;
            del *= x / ap;
            sum += del;
            if del.abs() < sum.abs() * 1e-15 {
                break;
            }
        }
        (sum * (-x + a * x.ln() - ln_ga).exp()).clamp(0.0, 1.0)
    } else {
        let mut b = x + 1.0 - a;
        let (mut c, mut d) = (1e300, 1.0 / b);
        let mut h = d;
        for i in 1..=400 {
            let i_f = i as f64;
            b += 2.0;
            if (lentz_step(&mut d, &mut c, &mut h, -i_f * (i_f - a), b) - 1.0).abs() < 1e-15 {
                break;
            }
        }
        (1.0 - ((-x + a * x.ln() - ln_ga).exp() * h).clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }
}

/// Chi-square cumulative distribution function for arbitrary real `df > 0`
/// via exact regularized lower incomplete gamma `P(df / 2, x / 2)`.
#[must_use]
pub fn chi_square_cdf(x: f64, df: f64) -> f64 {
    if !x.is_finite() || !df.is_finite() || x <= 0.0 || df <= 0.0 {
        return 0.0;
    }
    regularized_gamma_p(0.5 * df, 0.5 * x)
}

fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < 1e-300 {
        d = 1e-300;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=400 {
        let m_f = m as f64;
        let m2 = 2.0 * m_f;
        let aa1 = m_f * (b - m_f) * x / ((qam + m2) * (a + m2));
        lentz_step(&mut d, &mut c, &mut h, aa1, 1.0);
        let aa2 = -(a + m_f) * (qab + m_f) * x / ((a + m2) * (qap + m2));
        if (lentz_step(&mut d, &mut c, &mut h, aa2, 1.0) - 1.0).abs() < 1e-15 {
            break;
        }
    }
    h
}

/// Regularized incomplete beta function I_x(a, b) (Numerical Recipes §6.4).
#[must_use]
pub fn regularized_incomplete_beta(a: f64, b: f64, x: f64) -> f64 {
    if !x.is_finite() || !a.is_finite() || !b.is_finite() || a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bt =
        (log_gamma(a + b) - log_gamma(a) - log_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        (bt * beta_cf(a, b, x) / a).clamp(0.0, 1.0)
    } else {
        (1.0 - bt * beta_cf(b, a, 1.0 - x) / b).clamp(0.0, 1.0)
    }
}

/// F-distribution cumulative distribution function P(F_{df1, df2} <= x).
#[must_use]
pub fn f_cdf(x: f64, df1: f64, df2: f64) -> f64 {
    if !x.is_finite()
        || !df1.is_finite()
        || !df2.is_finite()
        || x <= 0.0
        || df1 <= 0.0
        || df2 <= 0.0
    {
        return 0.0;
    }
    let num = df1 * x;
    let z = if num.is_finite() {
        num / (num + df2)
    } else {
        1.0
    };
    regularized_incomplete_beta(0.5 * df1, 0.5 * df2, z)
}

/// Exact chi-square quantile via bracketed monotonic bisection over `chi_square_cdf`.
#[must_use]
pub fn chi_square_quantile(p: f64, df: f64) -> f64 {
    if !p.is_finite() || !df.is_finite() || df <= 0.0 || p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    let p_clamped = p.clamp(1e-15, 1.0 - 1e-15);
    let mut lo = 0.0_f64;
    let mut hi = (df + 10.0).max(10.0);
    while chi_square_cdf(hi, df) < p_clamped && hi < 1e12 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if chi_square_cdf(mid, df) < p_clamped {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Exact F-distribution quantile via bracketed monotonic bisection over `f_cdf`.
#[must_use]
pub fn f_quantile(p: f64, df1: f64, df2: f64) -> f64 {
    if !p.is_finite()
        || !df1.is_finite()
        || !df2.is_finite()
        || df1 <= 0.0
        || df2 <= 0.0
        || p <= 0.0
    {
        return 0.0;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    let p_clamped = p.clamp(1e-15, 1.0 - 1e-15);
    let mut lo = 0.0_f64;
    let mut hi = 10.0_f64;
    while f_cdf(hi, df1, df2) < p_clamped && hi < 1e18 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..96 {
        let mid = 0.5 * (lo + hi);
        if f_cdf(mid, df1, df2) < p_clamped {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Exact mode-anchored Poisson-mixture non-central chi-square CDF P(chi'^2_{df}(lambda) <= x).
#[must_use]
pub fn noncentral_chi_square_cdf(x: f64, df: f64, lambda: f64) -> f64 {
    if !x.is_finite() || !df.is_finite() || !lambda.is_finite() || x <= 0.0 || df <= 0.0 {
        return 0.0;
    }
    let lam = lambda.max(0.0);
    if lam <= 1e-15 {
        return chi_square_cdf(x, df);
    }
    let mu = 0.5 * lam;
    let j0 = mu.floor() as u64;
    let w0 = if j0 == 0 {
        (-mu).exp()
    } else {
        let j0_f = j0 as f64;
        (-mu + j0_f * mu.ln() - log_gamma(j0_f + 1.0)).exp()
    };
    let mut cdf = w0 * chi_square_cdf(x, df + 2.0 * (j0 as f64));
    let mut wj = w0;
    for step in 1..=100_000_u64 {
        let j = j0 + step;
        wj *= mu / (j as f64);
        let term = wj * chi_square_cdf(x, df + 2.0 * (j as f64));
        cdf += term;
        if wj < 1e-16 && term < 1e-16 {
            break;
        }
    }
    wj = w0;
    for j in (1..=j0).rev().take(100_000) {
        wj *= (j as f64) / mu;
        let term = wj * chi_square_cdf(x, df + 2.0 * ((j - 1) as f64));
        cdf += term;
        if wj < 1e-16 && term < 1e-16 {
            break;
        }
    }
    cdf.clamp(0.0, 1.0)
}

/// Exact mode-anchored Poisson-mixture non-central F CDF P(F'_{df1, df2}(lambda) <= x).
#[must_use]
pub fn noncentral_f_cdf(x: f64, df1: f64, df2: f64, lambda: f64) -> f64 {
    if !x.is_finite()
        || !df1.is_finite()
        || !df2.is_finite()
        || !lambda.is_finite()
        || x <= 0.0
        || df1 <= 0.0
        || df2 <= 0.0
    {
        return 0.0;
    }
    let lam = lambda.max(0.0);
    if lam <= 1e-15 {
        return f_cdf(x, df1, df2);
    }
    let num = df1 * x;
    let z = if num.is_finite() {
        num / (num + df2)
    } else {
        1.0
    };
    let mu = 0.5 * lam;
    let j0 = mu.floor() as u64;
    let w0 = if j0 == 0 {
        (-mu).exp()
    } else {
        let j0_f = j0 as f64;
        (-mu + j0_f * mu.ln() - log_gamma(j0_f + 1.0)).exp()
    };
    let mut cdf = w0 * regularized_incomplete_beta(0.5 * df1 + (j0 as f64), 0.5 * df2, z);
    let mut wj = w0;
    for step in 1..=100_000_u64 {
        let j = j0 + step;
        wj *= mu / (j as f64);
        let term = wj * regularized_incomplete_beta(0.5 * df1 + (j as f64), 0.5 * df2, z);
        cdf += term;
        if wj < 1e-16 && term < 1e-16 {
            break;
        }
    }
    wj = w0;
    for j in (1..=j0).rev().take(100_000) {
        wj *= (j as f64) / mu;
        let term = wj * regularized_incomplete_beta(0.5 * df1 + ((j - 1) as f64), 0.5 * df2, z);
        cdf += term;
        if wj < 1e-16 && term < 1e-16 {
            break;
        }
    }
    cdf.clamp(0.0, 1.0)
}

/// Student's t cumulative distribution function for arbitrary real `df > 0`.
#[must_use]
pub fn student_t_cdf(t: f64, df: f64) -> f64 {
    if !t.is_finite() {
        return if t.is_sign_negative() { 0.0 } else { 1.0 };
    }
    if !df.is_finite() || df <= 0.0 {
        return 0.5;
    }
    if df >= 100_000.0 {
        return normal_cdf(t);
    }
    if t == 0.0 {
        return 0.5;
    }
    let x = df / (df + t * t);
    let ib = regularized_incomplete_beta(0.5 * df, 0.5, x);
    if t > 0.0 {
        (1.0 - 0.5 * ib).clamp(0.0, 1.0)
    } else {
        (0.5 * ib).clamp(0.0, 1.0)
    }
}

/// Student's t quantile function for arbitrary real `df > 0`.
#[must_use]
pub fn student_t_quantile(p: f64, df: f64) -> f64 {
    if !p.is_finite() || !df.is_finite() || df <= 0.0 {
        return 0.0;
    }
    let p_clamped = p.clamp(1e-12, 1.0 - 1e-12);
    if df >= 100_000.0 {
        return normal_quantile(p_clamped);
    }
    if (df - 1.0).abs() < 1e-12 {
        return (std::f64::consts::PI * (p_clamped - 0.5)).tan();
    }
    if (df - 2.0).abs() < 1e-12 {
        let num = 2.0 * p_clamped - 1.0;
        let den = (2.0 * p_clamped * (1.0 - p_clamped)).sqrt().max(1e-12);
        return num / den;
    }

    let ln_c_nu =
        log_gamma((df + 1.0) / 2.0) - log_gamma(df / 2.0) - 0.5 * (df * std::f64::consts::PI).ln();
    let c_nu = ln_c_nu.exp();

    let mut x = normal_quantile(p_clamped);
    for _ in 0..16 {
        let cdf = student_t_cdf(x, df);
        let pdf = c_nu * (1.0 + x * x / df).powf(-(df + 1.0) / 2.0);
        if pdf < 1e-15 {
            break;
        }
        let diff = (cdf - p_clamped) / pdf;
        x -= diff;
        if diff.abs() < 1e-12 {
            break;
        }
    }
    if (student_t_cdf(x, df) - p_clamped).abs() <= 1e-9 {
        return x;
    }
    // Safe monotonic bisection fallback for extreme small-df tails
    let (mut lo, mut hi) = (-1.0_f64, 1.0_f64);
    while student_t_cdf(lo, df) > p_clamped && lo > -1e9 {
        lo *= 2.0;
    }
    while student_t_cdf(hi, df) < p_clamped && hi < 1e9 {
        hi *= 2.0;
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if student_t_cdf(mid, df) < p_clamped {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Lanczos log-gamma approximation
#[must_use]
pub fn log_gamma(x: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        return f64::INFINITY;
    }
    let p = [
        0.99999999999980993,
        676.5203681218851,
        -1259.1392167224028,
        771.32342877765313,
        -176.61502916214059,
        12.507343278686905,
        -0.138571095836526,
        9.9843695780195716e-6,
        1.5056327351493116e-7,
    ];
    if x < 0.5 {
        let sin_pix = (std::f64::consts::PI * x).sin();
        if sin_pix <= 0.0 {
            return f64::INFINITY;
        }
        std::f64::consts::PI.ln() - sin_pix.ln() - log_gamma(1.0 - x)
    } else {
        let z = x - 1.0;
        let mut a = p[0];
        for (i, &val) in p.iter().enumerate().skip(1) {
            a += val / (z + i as f64);
        }
        let t = z + 7.5;
        0.5 * (2.0 * std::f64::consts::PI).ln() + (z + 0.5) * t.ln() - t + a.ln()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dist_normal_cdf_and_quantile() {
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-6);
        assert!((normal_quantile(0.5) - 0.0).abs() < 1e-6);
        assert!((z_critical(0.95) - 1.96).abs() < 0.01);
    }

    #[test]
    fn test_student_t_quantile_no_cliff_at_df_30() {
        // Exact Student-t(df=30) 97.5th percentile is 2.042272 (previously clipped to 1.960 at df>=30)
        let t30 = student_t_quantile(0.975, 30.0);
        assert!((t30 - 2.042272).abs() < 1e-4, "got t30={t30}");

        // Smooth monotone convergence toward z=1.96 as df increases
        let t60 = student_t_quantile(0.975, 60.0);
        let t120 = student_t_quantile(0.975, 120.0);
        assert!(t30 > t60 && t60 > t120 && t120 > 1.97);
    }

    #[test]
    fn test_chi_square_and_student_t_exact_and_fractional_df() {
        // chi2(df=3) 95th percentile = 7.814727903251179
        let c3 = chi_square_cdf(7.814_727_903_251_179, 3.0);
        assert!((c3 - 0.95).abs() < 1e-11, "chi2(df=3) 95% mismatch: {c3}");

        // Fractional df = 1.5 strictly distinct from df = 2.0
        let c_frac = chi_square_cdf(2.5, 1.5);
        let c_int2 = chi_square_cdf(2.5, 2.0);
        assert!(
            (c_frac - c_int2).abs() > 0.05,
            "Fractional chi2 df=1.5 must not round to df=2.0: frac={c_frac}, int2={c_int2}"
        );

        // Fractional Student-t df = 2.5 strictly between df = 2.0 and df = 3.0
        let t_2 = student_t_cdf(1.5, 2.0);
        let t_2_5 = student_t_cdf(1.5, 2.5);
        let t_3 = student_t_cdf(1.5, 3.0);
        assert!(
            t_2 < t_2_5 && t_2_5 < t_3,
            "t2={t_2}, t2.5={t_2_5}, t3={t_3}"
        );
        let roundtrip = student_t_quantile(t_2_5, 2.5);
        assert!((roundtrip - 1.5).abs() < 1e-9, "roundtrip={roundtrip}");
    }
}
