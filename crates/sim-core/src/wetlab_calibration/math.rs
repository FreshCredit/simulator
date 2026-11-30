//! Special mathematical functions for Fisher-Snedecor F-distribution p-values.

/// Natural logarithm of Gamma function via Lanczos approximation (g=7, n=9) with Euler reflection for z < 0.5
pub fn ln_gamma(z: f64) -> f64 {
    if z <= 0.0 {
        return f64::INFINITY;
    }
    // Euler's reflection formula for z < 0.5: ln(Gamma(z)) = ln(pi) - ln(sin(pi * z)) - ln(Gamma(1 - z))
    if z < 0.5 {
        let sin_pi_z = (std::f64::consts::PI * z).sin();
        if sin_pi_z <= 0.0 {
            return f64::INFINITY;
        }
        return std::f64::consts::PI.ln() - sin_pi_z.ln() - ln_gamma(1.0 - z);
    }
    const COEFFS: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.5203681218851,
        -1259.1392167224028,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507343278686905,
        -0.138571095836524,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_312e-7,
    ];
    let mut x = COEFFS[0];
    for (i, &c) in COEFFS[1..].iter().enumerate() {
        x += c / (z + (i as f64));
    }
    let t = z + 6.5;
    0.5 * (2.0 * std::f64::consts::PI).ln() + (z - 0.5) * t.ln() - t + x.ln()
}

#[inline]
fn lentz_floor(val: f64) -> f64 {
    const TINY: f64 = 1e-30;
    if val.abs() < TINY {
        if val < 0.0 {
            -TINY
        } else {
            TINY
        }
    } else {
        val
    }
}

/// Continued fraction for incomplete beta function via modified Lentz's method
fn betacf(a: f64, b: f64, x: f64) -> f64 {
    const MAX_IT: usize = 200;
    const EPS: f64 = 1e-15;

    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;

    let mut c = 1.0;
    let mut d = lentz_floor(1.0 - qab * x / qap).recip();
    let mut h = d;

    for m in 1..=MAX_IT {
        let m_f = m as f64;
        let m2 = 2.0 * m_f;

        let aa_even = m_f * (b - m_f) * x / ((qam + m2) * (a + m2));
        d = lentz_floor(1.0 + aa_even * d).recip();
        c = lentz_floor(1.0 + aa_even / c);
        h *= d * c;

        let aa_odd = -(a + m_f) * (qab + m_f) * x / ((a + m2) * (qap + m2));
        d = lentz_floor(1.0 + aa_odd * d).recip();
        c = lentz_floor(1.0 + aa_odd / c);
        let del = d * c;
        h *= del;

        if (del - 1.0).abs() < EPS {
            break;
        }
    }
    h
}

/// Regularized incomplete beta function I_x(a, b) on [0, 1]
pub fn regularized_incomplete_beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    if !a.is_finite() || !b.is_finite() || a <= 0.0 || b <= 0.0 {
        return 0.0;
    }

    let ln_beta = ln_gamma(a) + ln_gamma(b) - ln_gamma(a + b);
    let front = (a * x.ln() + b * (1.0 - x).ln() - ln_beta).exp();

    if x < (a + 1.0) / (a + b + 2.0) {
        (front * betacf(a, b, x) / a).clamp(0.0, 1.0)
    } else {
        (1.0 - front * betacf(b, a, 1.0 - x) / b).clamp(0.0, 1.0)
    }
}

/// Exact Fisher-Snedecor F(df1, df2) upper tail p-value P(F >= f)
pub fn f_distribution_p_value(f_stat: f64, df1: f64, df2: f64) -> f64 {
    if !f_stat.is_finite() || f_stat <= 0.0 || df1 <= 0.0 || df2 <= 0.0 {
        return 1.0;
    }
    let x = df2 / (df2 + df1 * f_stat);
    let a = df2 / 2.0;
    let b = df1 / 2.0;
    regularized_incomplete_beta(a, b, x).clamp(0.0, 1.0)
}
