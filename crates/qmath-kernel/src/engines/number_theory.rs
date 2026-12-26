//! Pure-Rust Number Theory & Combinatorics Engine (arbitrary-precision BigInt).
//!
//! Includes deterministic/Miller-Rabin primality, Pollard's rho factorization, divisors,
//! Euler totient, Mobius mu, Extended GCD, CRT, mod_pow, mod_inv, Legendre/Jacobi,
//! discrete logarithm (BSGS), prime sieve, and exact BigInt combinatorics.

use std::collections::{BTreeMap, HashMap};

use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde_json::{Value, json};

use crate::safety::{MAX_FACTORIAL_N, MathError, MathResult};

pub fn parse_bigint(v: &Value) -> MathResult<BigInt> {
    if let Some(i) = v.as_i64() {
        return Ok(BigInt::from(i));
    }
    if let Some(u) = v.as_u64() {
        return Ok(BigInt::from(u));
    }
    if let Some(f) = v.as_f64() {
        if !f.is_finite() || f.fract() != 0.0 {
            return Err(MathError::Parse(format!("Expected exact integer value, got {v}.")));
        }
        if f.abs() > 9_007_199_254_740_991.0 {
            return Err(MathError::Parse(format!(
                "JSON floating-point number {v} exceeds exact 53-bit integer precision; pass large integers as a string (e.g. \"1.23e28\" or full digits)."
            )));
        }
        return Ok(BigInt::from(f as i64));
    }
    if let Some(s) = v.as_str() {
        return parse_bigint_str(s);
    }
    Err(MathError::Parse(format!("Expected integer value, got {v}.")))
}

fn parse_bigint_str(raw: &str) -> MathResult<BigInt> {
    let cleaned = raw.trim().replace('_', "");
    if cleaned.is_empty() {
        return Err(MathError::Parse("Integer string cannot be empty.".into()));
    }
    let (negative, rest) = if let Some(r) = cleaned.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = cleaned.strip_prefix('+') {
        (false, r)
    } else {
        (false, cleaned.as_str())
    };
    if rest.is_empty() {
        return Err(MathError::Parse(format!("Invalid integer '{raw}'.")));
    }

    let (mantissa, exp) = if let Some((m, e_str)) = rest.split_once(['e', 'E']) {
        let e = e_str
            .trim()
            .parse::<i64>()
            .map_err(|_| MathError::Parse(format!("Invalid exponent in integer '{raw}'.")))?;
        if e.abs() > 10_000 {
            return Err(MathError::Safety(format!(
                "Exponent {e} in '{raw}' exceeds safety limit (10000)."
            )));
        }
        (m, e)
    } else {
        (rest, 0i64)
    };

    if mantissa.is_empty() {
        return Err(MathError::Parse(format!("Invalid integer '{raw}'.")));
    }

    let (int_part, frac_part_raw) = if let Some((ip, fp)) = mantissa.split_once('.') {
        if fp.contains('.') {
            return Err(MathError::Parse(format!("Invalid integer '{raw}'.")));
        }
        (ip, fp)
    } else {
        (mantissa, "")
    };

    if (int_part.is_empty() && frac_part_raw.is_empty())
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part_raw.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(MathError::Parse(format!("Invalid integer '{raw}'.")));
    }

    let frac_part = frac_part_raw.trim_end_matches('0');
    let shift = exp - (frac_part.len() as i64);

    let mut digits = if shift < 0 {
        if !frac_part.is_empty() {
            return Err(MathError::Parse(format!("'{raw}' is not an exact integer.")));
        }
        let drop_zeros = (-shift) as usize;
        if int_part.len() <= drop_zeros
            || !int_part.as_bytes()[int_part.len() - drop_zeros..]
                .iter()
                .all(|&b| b == b'0')
        {
            return Err(MathError::Parse(format!("'{raw}' is not an exact integer.")));
        }
        int_part[..int_part.len() - drop_zeros].to_string()
    } else {
        let extra = shift as usize;
        if int_part.len() + frac_part.len() + extra > 10_000 {
            return Err(MathError::Safety(format!(
                "Integer '{raw}' exceeds 10000-digit safety limit."
            )));
        }
        let mut s = String::with_capacity(int_part.len() + frac_part.len() + extra);
        s.push_str(int_part);
        s.push_str(frac_part);
        s.extend(std::iter::repeat_n('0', extra));
        s
    };

    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        return Ok(BigInt::zero());
    }
    if negative {
        digits = format!("-{trimmed}");
    } else {
        digits = trimmed.to_string();
    }
    digits
        .parse::<BigInt>()
        .map_err(|_| MathError::Parse(format!("Invalid integer '{raw}'.")))
}

/// Fast modular exponentiation base^exp mod m for BigInt.
pub fn mod_pow(base: &BigInt, exp: &BigInt, modulus: &BigInt) -> MathResult<BigInt> {
    if !modulus.is_positive() {
        return Err(MathError::Domain("Modulus must be positive.".into()));
    }
    if exp.is_negative() {
        let inv = mod_inv(base, modulus)?;
        return Ok(inv.modpow(&(-exp), modulus));
    }
    Ok(base.modpow(exp, modulus))
}

/// Modular multiplicative inverse a^(-1) mod m.
pub fn mod_inv(a: &BigInt, m: &BigInt) -> MathResult<BigInt> {
    if !m.is_positive() {
        return Err(MathError::Domain("Modulus must be positive.".into()));
    }
    let egcd = a.extended_gcd(m);
    if !egcd.gcd.is_one() {
        return Err(MathError::Domain(format!(
            "Modular inverse does not exist: gcd({a}, {m}) = {} != 1.",
            egcd.gcd
        )));
    }
    Ok(((egcd.x % m) + m) % m)
}

/// Strong Miller-Rabin primality test (deterministic for all u64 and strong 24-base for arbitrary BigInt).
pub fn is_prime(n: &BigInt) -> bool {
    if n <= &BigInt::one() {
        return false;
    }
    let small_primes: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    for &p in &small_primes {
        let bp = BigInt::from(p);
        if n == &bp {
            return true;
        }
        if (n % &bp).is_zero() {
            return false;
        }
    }
    // Write n - 1 = d * 2^s
    let n_minus_1 = n - BigInt::one();
    let mut d = n_minus_1.clone();
    let mut s = 0u32;
    while d.is_even() {
        d >>= 1;
        s += 1;
    }

    let witnesses: [u64; 16] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53];
    for &a_u in &witnesses {
        let a = BigInt::from(a_u);
        if &a >= n {
            break;
        }
        let mut x = a.modpow(&d, n);
        if x.is_one() || x == n_minus_1 {
            continue;
        }
        let mut composite = true;
        for _ in 1..s {
            x = (&x * &x) % n;
            if x == n_minus_1 {
                composite = false;
                break;
            }
        }
        if composite {
            return false;
        }
    }
    true
}

/// Prime factorization via trial division + Brent/Pollard's rho algorithm.
pub fn factor_integer(n_in: &BigInt) -> MathResult<BTreeMap<BigInt, u32>> {
    if n_in.is_zero() {
        return Err(MathError::Domain("0 has infinitely many factors.".into()));
    }
    let mut factors: BTreeMap<BigInt, u32> = BTreeMap::new();
    let mut n = n_in.abs();
    if n_in.is_negative() {
        factors.insert(BigInt::from(-1), 1);
    }
    if n.is_one() {
        return Ok(factors);
    }

    // Trial division for small primes up to 10,000
    for p in [2u64, 3, 5] {
        let bp = BigInt::from(p);
        while (&n % &bp).is_zero() {
            *factors.entry(bp.clone()).or_insert(0) += 1;
            n /= &bp;
        }
    }
    let mut d = 7u64;
    let steps = [4u64, 2, 4, 2, 4, 6, 2, 6];
    let mut si = 0;
    while d <= 10_000 && BigInt::from(d * d) <= n {
        let bd = BigInt::from(d);
        while (&n % &bd).is_zero() {
            *factors.entry(bd.clone()).or_insert(0) += 1;
            n /= &bd;
        }
        d += steps[si];
        si = (si + 1) & 7;
    }

    if n > BigInt::one() {
        factor_rec(&n, &mut factors);
    }
    Ok(factors)
}

fn factor_rec(n: &BigInt, out: &mut BTreeMap<BigInt, u32>) {
    if n <= &BigInt::one() {
        return;
    }
    if is_prime(n) {
        *out.entry(n.clone()).or_insert(0) += 1;
        return;
    }
    if let Some(d) = pollard_rho(n) {
        factor_rec(&d, out);
        factor_rec(&(n / &d), out);
    } else {
        *out.entry(n.clone()).or_insert(0) += 1;
    }
}

fn pollard_rho(n: &BigInt) -> Option<BigInt> {
    if n.is_even() {
        return Some(BigInt::from(2));
    }
    for c_val in 1u64..40 {
        let c = BigInt::from(c_val);
        let mut x = BigInt::from(2u64);
        let mut y = BigInt::from(2u64);
        let mut d = BigInt::one();
        let mut iters = 0usize;
        while d.is_one() && iters < 200_000 {
            x = (&x * &x + &c) % n;
            y = (&y * &y + &c) % n;
            y = (&y * &y + &c) % n;
            let diff = (&x - &y).abs();
            d = diff.gcd(n);
            iters += 1;
        }
        if d > BigInt::one() && &d < n {
            return Some(d);
        }
    }
    None
}

pub fn euler_totient(n: &BigInt) -> MathResult<BigInt> {
    if !n.is_positive() {
        return Err(MathError::Domain("Euler totient requires n >= 1.".into()));
    }
    if n.is_one() {
        return Ok(BigInt::one());
    }
    let facs = factor_integer(n)?;
    let mut res = n.clone();
    for (p, _) in facs {
        res = (res / &p) * (&p - BigInt::one());
    }
    Ok(res)
}

pub fn mobius_mu(n: &BigInt) -> MathResult<i32> {
    if !n.is_positive() {
        return Err(MathError::Domain("Mobius function requires n >= 1.".into()));
    }
    if n.is_one() {
        return Ok(1);
    }
    let facs = factor_integer(n)?;
    for &exp in facs.values() {
        if exp > 1 {
            return Ok(0);
        }
    }
    Ok(if facs.len() % 2 == 0 { 1 } else { -1 })
}

pub fn all_divisors(n: &BigInt) -> MathResult<Vec<BigInt>> {
    if !n.is_positive() {
        return Err(MathError::Domain("Divisors requires positive integer n.".into()));
    }
    let facs = factor_integer(n)?;
    let mut divs = vec![BigInt::one()];
    for (p, exp) in facs {
        let current_len = divs.len();
        if current_len * ((exp as usize) + 1) > 10_000 {
            return Err(MathError::Safety("Number has more than 10,000 divisors.".into()));
        }
        let mut pk = BigInt::one();
        for _ in 0..exp {
            pk *= &p;
            for i in 0..current_len {
                let next = &divs[i] * &pk;
                divs.push(next);
            }
        }
    }
    divs.sort();
    Ok(divs)
}

/// Chinese Remainder Theorem for simultaneous congruences x ≡ r_i (mod m_i).
pub fn chinese_remainder(remainders: &[BigInt], moduli: &[BigInt]) -> MathResult<(BigInt, BigInt)> {
    if remainders.is_empty() || remainders.len() != moduli.len() {
        return Err(MathError::Dimension("Remainders and moduli must be non-empty of equal length.".into()));
    }
    let mut r = ((&remainders[0] % &moduli[0]) + &moduli[0]) % &moduli[0];
    let mut m = moduli[0].clone();
    for (ri, mi) in remainders.iter().zip(moduli.iter()).skip(1) {
        if !mi.is_positive() {
            return Err(MathError::Domain("All moduli in CRT must be positive.".into()));
        }
        let egcd = m.extended_gcd(mi);
        let g = egcd.gcd;
        let diff = ri - &r;
        if !(&diff % &g).is_zero() {
            return Err(MathError::Domain(
                "CRT system is inconsistent: remainders incompatible modulo gcd of moduli.".into(),
            ));
        }
        let m_lcm = (&m / &g) * mi;
        let k = ((&diff / &g) * egcd.x) % (mi / &g);
        r = ((&r + &m * k) % &m_lcm + &m_lcm) % &m_lcm;
        m = m_lcm;
    }
    Ok((r, m))
}

/// Jacobi symbol (a / n) for odd positive n.
pub fn jacobi_symbol(a_in: &BigInt, n_in: &BigInt) -> MathResult<i32> {
    if !n_in.is_positive() || n_in.is_even() {
        return Err(MathError::Domain("Jacobi symbol (a/n) requires odd positive integer n.".into()));
    }
    let mut a = ((a_in % n_in) + n_in) % n_in;
    let mut n = n_in.clone();
    let mut result = 1i32;
    let eight = BigInt::from(8);
    let four = BigInt::from(4);
    let three = BigInt::from(3);
    let five = BigInt::from(5);

    while !a.is_zero() {
        while a.is_even() {
            a >>= 1;
            let r = &n % &eight;
            if r == three || r == five {
                result = -result;
            }
        }
        std::mem::swap(&mut a, &mut n);
        if &a % &four == three && &n % &four == three {
            result = -result;
        }
        a %= &n;
    }
    Ok(if n.is_one() { result } else { 0 })
}

/// Baby-Step Giant-Step discrete log: find smallest x >= 0 such that g^x ≡ h (mod p).
pub fn discrete_log_bsgs(g: u64, h: u64, p: u64) -> MathResult<Option<u64>> {
    if p < 2 {
        return Err(MathError::Domain("Modulus must be >= 2.".into()));
    }
    let m = ((p as f64).sqrt().ceil() as u64).max(1);
    if m > 2_000_000 {
        return Err(MathError::Safety("BSGS modulus too large (> 4e12) for fast interactive query.".into()));
    }
    let g_mod = g % p;
    let h_mod = h % p;
    let mut table = HashMap::with_capacity(m as usize);
    let mut cur = 1u128;
    for j in 0..m {
        table.entry(cur as u64).or_insert(j);
        cur = (cur * (g_mod as u128)) % (p as u128);
    }
    // factor = g^(-m) mod p
    let gm = mod_pow(&BigInt::from(g_mod), &BigInt::from(m), &BigInt::from(p))?;
    let inv_gm = mod_inv(&gm, &BigInt::from(p))?.to_u64().unwrap_or(0);
    let mut gamma = h_mod as u128;
    for i in 0..=m {
        if let Some(&j) = table.get(&(gamma as u64)) {
            return Ok(Some(i * m + j));
        }
        gamma = (gamma * (inv_gm as u128)) % (p as u128);
    }
    Ok(None)
}

/// Sieve of Eratosthenes up to limit (capped at 2,000,000).
pub fn sieve_primes(limit: usize) -> MathResult<Vec<usize>> {
    if limit > 2_000_000 {
        return Err(MathError::Safety("Prime sieve limit capped at 2,000,000.".into()));
    }
    if limit < 2 {
        return Ok(vec![]);
    }
    let mut is_p = vec![true; limit + 1];
    is_p[0] = false;
    is_p[1] = false;
    let mut p = 2;
    while p * p <= limit {
        if is_p[p] {
            let mut m = p * p;
            while m <= limit {
                is_p[m] = false;
                m += p;
            }
        }
        p += 1;
    }
    Ok((2..=limit).filter(|&i| is_p[i]).collect())
}

// ============================================================================
// Exact BigInt Combinatorics
// ============================================================================

pub fn factorial_big(n: u64) -> MathResult<BigInt> {
    if n > MAX_FACTORIAL_N {
        return Err(MathError::Safety(format!("Factorial n ({n}) exceeds safety limit ({MAX_FACTORIAL_N}).")));
    }
    let mut acc = BigInt::one();
    for k in 2..=n {
        acc *= k;
    }
    Ok(acc)
}

pub fn binomial_big(n: u64, k: u64) -> MathResult<BigInt> {
    if n > 20_000 {
        return Err(MathError::Safety("Binomial n capped at 20,000.".into()));
    }
    if k > n {
        return Ok(BigInt::zero());
    }
    let k_eff = k.min(n - k);
    let mut res = BigInt::one();
    for i in 1..=k_eff {
        res = (res * BigInt::from(n - k_eff + i)) / BigInt::from(i);
    }
    Ok(res)
}

pub fn fibonacci_big(n: u64) -> MathResult<BigInt> {
    if n > 100_000 {
        return Err(MathError::Safety("Fibonacci index capped at 100,000.".into()));
    }
    // Fast doubling algorithm O(log n)!
    fn fib_pair(n: u64) -> (BigInt, BigInt) {
        if n == 0 {
            return (BigInt::zero(), BigInt::one());
        }
        let (a, b) = fib_pair(n >> 1);
        let c = &a * ((&b << 1) - &a);
        let d = &a * &a + &b * &b;
        if n & 1 == 0 {
            (c, d)
        } else {
            let next = &c + &d;
            (d, next)
        }
    }
    Ok(fib_pair(n).0)
}

pub fn catalan_big(n: u64) -> MathResult<BigInt> {
    if n > 5_000 {
        return Err(MathError::Safety("Catalan index capped at 5,000.".into()));
    }
    Ok(binomial_big(2 * n, n)? / BigInt::from(n + 1))
}

pub fn partitions_p(n: usize) -> MathResult<BigInt> {
    if n > 5_000 {
        return Err(MathError::Safety("Partition count p(n) capped at n <= 5,000.".into()));
    }
    // Euler's pentagonal number theorem recurrence O(n * sqrt(n))!
    let mut p = vec![BigInt::zero(); n + 1];
    p[0] = BigInt::one();
    for i in 1..=n {
        let mut sum = BigInt::zero();
        let mut k: isize = 1;
        loop {
            let g1 = (k * (3 * k - 1) / 2) as usize;
            let g2 = (k * (3 * k + 1) / 2) as usize;
            if g1 > i {
                break;
            }
            let sign = if k % 2 == 1 { 1 } else { -1 };
            if sign > 0 {
                sum += &p[i - g1];
                if g2 <= i {
                    sum += &p[i - g2];
                }
            } else {
                sum -= &p[i - g1];
                if g2 <= i {
                    sum -= &p[i - g2];
                }
            }
            k += 1;
        }
        p[i] = sum;
    }
    Ok(p[n].clone())
}

pub fn bell_big(n: usize) -> MathResult<BigInt> {
    if n > 500 {
        return Err(MathError::Safety("Bell number B(n) capped at n <= 500.".into()));
    }
    if n == 0 {
        return Ok(BigInt::one());
    }
    let mut row = vec![BigInt::one()];
    for _ in 1..=n {
        let mut next = Vec::with_capacity(row.len() + 1);
        next.push(row.last().unwrap().clone());
        for j in 0..row.len() {
            let v = &next[j] + &row[j];
            next.push(v);
        }
        row = next;
    }
    Ok(row[0].clone())
}

pub fn stirling_s2(n: usize, k: usize) -> MathResult<BigInt> {
    if n > 500 {
        return Err(MathError::Safety("Stirling S2(n,k) capped at n <= 500.".into()));
    }
    if k == 0 {
        return Ok(if n == 0 { BigInt::one() } else { BigInt::zero() });
    }
    if k > n {
        return Ok(BigInt::zero());
    }
    let mut dp = vec![vec![BigInt::zero(); k + 1]; n + 1];
    dp[0][0] = BigInt::one();
    for i in 1..=n {
        for j in 1..=k.min(i) {
            dp[i][j] = BigInt::from(j) * &dp[i - 1][j] + &dp[i - 1][j - 1];
        }
    }
    Ok(dp[n][k].clone())
}

/// Master dispatcher for `number_theory` tool.
pub fn dispatch_number_theory(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "is_prime" | "primeq" => {
            let n = parse_bigint(&params["n"])?;
            Ok(json!({ "n": n.to_string(), "is_prime": is_prime(&n) }))
        }
        "factor_int" | "factor" => {
            let n = parse_bigint(&params["n"])?;
            let facs = factor_integer(&n)?;
            let pairs: Vec<Value> = facs.iter().map(|(p, &e)| json!([p.to_string(), e])).collect();
            let pretty = facs
                .iter()
                .map(|(p, &e)| if e == 1 { p.to_string() } else { format!("{p}^{e}") })
                .collect::<Vec<_>>()
                .join(" * ");
            Ok(json!({
                "n": n.to_string(),
                "factors": pairs,
                "pretty": if pretty.is_empty() { "1".to_string() } else { pretty },
                "is_prime": facs.len() == 1 && facs.values().next() == Some(&1) && n > BigInt::one(),
            }))
        }
        "divisors" => {
            let n = parse_bigint(&params["n"])?;
            let divs = all_divisors(&n)?;
            let sum: BigInt = divs.iter().sum();
            Ok(json!({
                "n": n.to_string(),
                "count": divs.len(),
                "sum": sum.to_string(),
                "divisors": divs.iter().map(ToString::to_string).collect::<Vec<_>>(),
            }))
        }
        "totient" | "euler_phi" => {
            let n = parse_bigint(&params["n"])?;
            Ok(json!({ "n": n.to_string(), "totient": euler_totient(&n)?.to_string() }))
        }
        "mobius" => {
            let n = parse_bigint(&params["n"])?;
            Ok(json!({ "n": n.to_string(), "mobius": mobius_mu(&n)? }))
        }
        "next_prime" => {
            let mut cur = parse_bigint(&params["n"])? + BigInt::one();
            if cur < BigInt::from(2) {
                cur = BigInt::from(2);
            }
            if cur > BigInt::from(2) && cur.is_even() {
                cur += BigInt::one();
            }
            while !is_prime(&cur) {
                cur += BigInt::from(2);
            }
            Ok(json!({ "next_prime": cur.to_string() }))
        }
        "prime_range" | "prime_pi" | "nth_prime" => {
            let lower = op.to_lowercase();
            if lower == "nth_prime" {
                let k = params["n"].as_u64().ok_or_else(|| MathError::Parse("Provide positive integer 'n'.".into()))? as usize;
                if k == 0 || k > 100_000 {
                    return Err(MathError::Safety("nth_prime supports 1 <= n <= 100,000.".into()));
                }
                let bound = if k < 6 { 15 } else { ((k as f64) * ((k as f64).ln() + (k as f64).ln().ln())).ceil() as usize + 32 };
                let ps = sieve_primes(bound)?;
                return Ok(json!({ "n": k, "nth_prime": ps[k - 1] }));
            }
            let max_v = params["n"].as_u64().or_else(|| params["end"].as_u64()).ok_or_else(|| MathError::Parse("Provide 'n' or 'end'.".into()))? as usize;
            let start = params["start"].as_u64().unwrap_or(2) as usize;
            let ps: Vec<usize> = sieve_primes(max_v)?.into_iter().filter(|&p| p >= start).collect();
            if lower == "prime_pi" {
                Ok(json!({ "n": max_v, "prime_pi": ps.len() }))
            } else {
                Ok(json!({ "start": start, "end": max_v, "count": ps.len(), "primes": ps }))
            }
        }
        "gcd_lcm" | "extended_gcd" => {
            let a = parse_bigint(&params["a"])?;
            let b = parse_bigint(&params["b"])?;
            let egcd = a.extended_gcd(&b);
            let lcm = if egcd.gcd.is_zero() {
                BigInt::zero()
            } else {
                (&a / &egcd.gcd).abs() * b.abs()
            };
            Ok(json!({
                "a": a.to_string(),
                "b": b.to_string(),
                "gcd": egcd.gcd.to_string(),
                "lcm": lcm.to_string(),
                "bezout_x": egcd.x.to_string(),
                "bezout_y": egcd.y.to_string(),
                "identity": format!("({})*({}) + ({})*({}) = {}", egcd.x, a, egcd.y, b, egcd.gcd),
            }))
        }
        "crt" => {
            let rems: Vec<BigInt> = params["remainders"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'remainders' array.".into()))?
                .iter()
                .map(parse_bigint)
                .collect::<MathResult<_>>()?;
            let mods: Vec<BigInt> = params["moduli"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'moduli' array.".into()))?
                .iter()
                .map(parse_bigint)
                .collect::<MathResult<_>>()?;
            let (x, m) = chinese_remainder(&rems, &mods)?;
            Ok(json!({ "solution": x.to_string(), "modulus": m.to_string(), "congruence": format!("x ≡ {x} (mod {m})") }))
        }
        "mod_pow" => {
            let a = parse_bigint(&params["a"])?;
            let e = parse_bigint(&params["exp"])?;
            let m = parse_bigint(&params["modulus"])?;
            let r = mod_pow(&a, &e, &m)?;
            Ok(json!({ "result": r.to_string() }))
        }
        "mod_inv" => {
            let a = parse_bigint(&params["a"])?;
            let m = parse_bigint(&params["modulus"])?;
            let r = mod_inv(&a, &m)?;
            Ok(json!({ "inverse": r.to_string() }))
        }
        "jacobi" | "legendre" => {
            let a = parse_bigint(&params["a"])?;
            let n = parse_bigint(&params["n"])?;
            Ok(json!({ "symbol": jacobi_symbol(&a, &n)? }))
        }
        "discrete_log" => {
            let g = params["base"].as_u64().ok_or_else(|| MathError::Parse("Provide 'base'.".into()))?;
            let h = params["target"].as_u64().ok_or_else(|| MathError::Parse("Provide 'target'.".into()))?;
            let p = params["modulus"].as_u64().ok_or_else(|| MathError::Parse("Provide 'modulus'.".into()))?;
            let sol = discrete_log_bsgs(g, h, p)?;
            Ok(json!({ "found": sol.is_some(), "exponent": sol }))
        }
        "combinatorics" => {
            let kind = params["kind"].as_str().unwrap_or("binomial").to_lowercase();
            let n = params["n"].as_u64().ok_or_else(|| MathError::Parse("Provide non-negative integer 'n'.".into()))?;
            let k = params["k"].as_u64().unwrap_or(0);
            let val = match kind.as_str() {
                "factorial" => factorial_big(n)?,
                "binomial" | "ncr" | "combinations" => binomial_big(n, k)?,
                "permutations" | "npr" => {
                    if k > n { BigInt::zero() } else { binomial_big(n, k)? * factorial_big(k)? }
                }
                "subfactorial" | "derangements" => {
                    if n > 2_000 { return Err(MathError::Safety("Derangements capped at n <= 2,000.".into())); }
                    let (mut d0, mut d1) = (BigInt::one(), BigInt::zero());
                    if n == 0 { d0 } else if n == 1 { d1 } else {
                        for i in 2..=n {
                            let d2 = BigInt::from(i - 1) * (&d1 + &d0);
                            d0 = d1;
                            d1 = d2;
                        }
                        d1
                    }
                }
                "fibonacci" => fibonacci_big(n)?,
                "lucas" => {
                    if n == 0 { BigInt::from(2) } else { fibonacci_big(n - 1)? + fibonacci_big(n + 1)? }
                }
                "catalan" => catalan_big(n)?,
                "bell" => bell_big(n as usize)?,
                "stirling2" => stirling_s2(n as usize, k as usize)?,
                "partitions" => partitions_p(n as usize)?,
                _ => return Err(MathError::Unsupported(format!("Unknown combinatorics kind '{kind}'."))),
            };
            Ok(json!({ "kind": kind, "n": n, "k": k, "value": val.to_string() }))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown number_theory operation '{op}'. Supported: is_prime, factor_int, divisors, totient, mobius, next_prime, prime_range, prime_pi, nth_prime, gcd_lcm, extended_gcd, crt, mod_pow, mod_inv, jacobi, discrete_log, combinatorics."
        ))),
    }
}
