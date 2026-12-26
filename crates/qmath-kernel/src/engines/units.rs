//! Physical Units, SI Dimensional Analysis (7 Base Dimensions), Compound Unit Expressions,
//! and CODATA 2022 Physical & Astronomical Constants Engine (Pure Rust!).

use serde_json::{Value, json};

use crate::safety::{MathError, MathResult};

/// Exponent vector for the 7 SI base dimensions: [Length L, Mass M, Time T, Current I, Temp Θ, Amount N, Luminosity J].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dim([i8; 7]);

const DIM_NAMES: [&str; 7] = ["L", "M", "T", "I", "Θ", "N", "J"];

impl Dim {
    const NONE: Self = Self([0; 7]);
    const L: Self = Self([1, 0, 0, 0, 0, 0, 0]);
    const M: Self = Self([0, 1, 0, 0, 0, 0, 0]);
    const T: Self = Self([0, 0, 1, 0, 0, 0, 0]);
    const I: Self = Self([0, 0, 0, 1, 0, 0, 0]);
    const THETA: Self = Self([0, 0, 0, 0, 1, 0, 0]);
    const N: Self = Self([0, 0, 0, 0, 0, 1, 0]);
    const J: Self = Self([0, 0, 0, 0, 0, 0, 1]);

    fn mul(self, rhs: Self) -> Self {
        let mut out = [0i8; 7];
        for i in 0..7 { out[i] = self.0[i] + rhs.0[i]; }
        Self(out)
    }
    #[allow(dead_code)]
    fn div(self, rhs: Self) -> Self {
        let mut out = [0i8; 7];
        for i in 0..7 { out[i] = self.0[i] - rhs.0[i]; }
        Self(out)
    }
    fn pow(self, p: i8) -> Self {
        let mut out = [0i8; 7];
        for i in 0..7 { out[i] = self.0[i] * p; }
        Self(out)
    }
    fn format_str(self) -> String {
        let mut parts = Vec::new();
        for i in 0..7 {
            if self.0[i] == 1 {
                parts.push(format!("[{}]", DIM_NAMES[i]));
            } else if self.0[i] != 0 {
                parts.push(format!("[{}]^{}", DIM_NAMES[i], self.0[i]));
            }
        }
        if parts.is_empty() { "dimensionless".into() } else { parts.join(" ") }
    }
}

#[derive(Debug, Clone, Copy)]
struct UnitDef {
    scale: f64, // value in SI base units = value * scale + offset
    offset: f64,
    dim: Dim,
}

fn lookup_base_unit(sym: &str) -> Option<UnitDef> {
    let d_vel = Dim([1, 0, -1, 0, 0, 0, 0]);
    let d_acc = Dim([1, 0, -2, 0, 0, 0, 0]);
    let d_force = Dim([1, 1, -2, 0, 0, 0, 0]);
    let d_energy = Dim([2, 1, -2, 0, 0, 0, 0]);
    let d_power = Dim([2, 1, -3, 0, 0, 0, 0]);
    let d_press = Dim([-1, 1, -2, 0, 0, 0, 0]);
    let d_freq = Dim([0, 0, -1, 0, 0, 0, 0]);
    let d_charge = Dim([0, 0, 1, 1, 0, 0, 0]);
    let d_volt = Dim([2, 1, -3, -1, 0, 0, 0]);
    let d_ohm = Dim([2, 1, -3, -2, 0, 0, 0]);
    let d_farad = Dim([-2, -1, 4, 2, 0, 0, 0]);
    let d_tesla = Dim([0, 1, -2, -1, 0, 0, 0]);
    let d_area = Dim([2, 0, 0, 0, 0, 0, 0]);
    let d_vol = Dim([3, 0, 0, 0, 0, 0, 0]);

    let u = |scale: f64, dim: Dim| UnitDef { scale, offset: 0.0, dim };
    match sym {
        // Length
        "m" | "meter" | "meters" => Some(u(1.0, Dim::L)),
        "in" | "inch" | "inches" => Some(u(0.0254, Dim::L)),
        "ft" | "foot" | "feet" => Some(u(0.3048, Dim::L)),
        "yd" | "yard" => Some(u(0.9144, Dim::L)),
        "mi" | "mile" | "miles" => Some(u(1609.344, Dim::L)),
        "nmi" => Some(u(1852.0, Dim::L)),
        "Angstrom" | "angstrom" | "Å" => Some(u(1e-10, Dim::L)),
        "AU" | "au" => Some(u(149_597_870_700.0, Dim::L)),
        "ly" | "lightyear" => Some(u(9.4607304725808e15, Dim::L)),
        "pc" | "parsec" => Some(u(3.085_677_581_491_367e16, Dim::L)),
        "bohr" | "a0" => Some(u(5.29177210903e-11, Dim::L)),
        // Area & Volume
        "ha" | "hectare" => Some(u(1e4, d_area)),
        "acre" => Some(u(4046.8564224, d_area)),
        "L" | "l" | "liter" | "litre" => Some(u(1e-3, d_vol)),
        "gal" | "gallon" => Some(u(3.785411784e-3, d_vol)),
        // Mass
        "g" | "gram" => Some(u(1e-3, Dim::M)),
        "t" | "tonne" => Some(u(1e3, Dim::M)),
        "lb" | "pound" | "lbs" => Some(u(0.45359237, Dim::M)),
        "oz" | "ounce" => Some(u(0.028349523125, Dim::M)),
        "Da" | "amu" | "u" => Some(u(1.66053906660e-27, Dim::M)),
        // Time
        "s" | "sec" | "second" | "seconds" => Some(u(1.0, Dim::T)),
        "min" | "minute" | "minutes" => Some(u(60.0, Dim::T)),
        "h" | "hr" | "hour" | "hours" => Some(u(3600.0, Dim::T)),
        "day" | "days" | "d" => Some(u(86400.0, Dim::T)),
        "week" | "wk" => Some(u(604800.0, Dim::T)),
        "yr" | "year" | "years" => Some(u(31_557_600.0, Dim::T)),
        // Velocity & Accel
        "knot" | "kt" => Some(u(1852.0 / 3600.0, d_vel)),
        "mph" => Some(u(1609.344 / 3600.0, d_vel)),
        "c" => Some(u(299_792_458.0, d_vel)),
        "g0" => Some(u(9.80665, d_acc)),
        // Force, Energy, Power, Pressure
        "N" | "newton" => Some(u(1.0, d_force)),
        "dyn" | "dyne" => Some(u(1e-5, d_force)),
        "lbf" => Some(u(4.4482216152605, d_force)),
        "J" | "joule" => Some(u(1.0, d_energy)),
        "erg" => Some(u(1e-7, d_energy)),
        "cal" => Some(u(4.184, d_energy)),
        "kcal" => Some(u(4184.0, d_energy)),
        "Wh" => Some(u(3600.0, d_energy)),
        "kWh" => Some(u(3.6e6, d_energy)),
        "eV" => Some(u(1.602176634e-19, d_energy)),
        "Hartree" | "Eh" => Some(u(4.3597447222071e-18, d_energy)),
        "BTU" | "btu" => Some(u(1055.05585262, d_energy)),
        "W" | "watt" => Some(u(1.0, d_power)),
        "hp" => Some(u(745.6998715822702, d_power)),
        "Pa" | "pascal" => Some(u(1.0, d_press)),
        "bar" => Some(u(1e5, d_press)),
        "atm" => Some(u(101325.0, d_press)),
        "torr" | "mmHg" => Some(u(101325.0 / 760.0, d_press)),
        "psi" => Some(u(6894.757293168361, d_press)),
        // Frequency, EM, Temp, Amount
        "Hz" | "hertz" => Some(u(1.0, d_freq)),
        "rpm" => Some(u(1.0 / 60.0, d_freq)),
        "A" | "ampere" | "amp" => Some(u(1.0, Dim::I)),
        "C" | "coulomb" => Some(u(1.0, d_charge)),
        "V" | "volt" => Some(u(1.0, d_volt)),
        "ohm" | "Ohm" | "Ω" => Some(u(1.0, d_ohm)),
        "F" | "farad" => Some(u(1.0, d_farad)),
        "T" | "tesla" => Some(u(1.0, d_tesla)),
        "G" | "gauss" => Some(u(1e-4, d_tesla)),
        "K" | "kelvin" => Some(u(1.0, Dim::THETA)),
        "degC" | "celsius" | "°C" => Some(UnitDef { scale: 1.0, offset: 273.15, dim: Dim::THETA }),
        "degF" | "fahrenheit" | "°F" => Some(UnitDef { scale: 5.0 / 9.0, offset: 273.15 - 32.0 * 5.0 / 9.0, dim: Dim::THETA }),
        "mol" | "mole" => Some(u(1.0, Dim::N)),
        "cd" | "candela" => Some(u(1.0, Dim::J)),
        // Dimensionless: angle & data
        "rad" | "radian" => Some(u(1.0, Dim::NONE)),
        "deg" | "degree" | "°" => Some(u(std::f64::consts::PI / 180.0, Dim::NONE)),
        "arcmin" => Some(u(std::f64::consts::PI / 10800.0, Dim::NONE)),
        "arcsec" => Some(u(std::f64::consts::PI / 648000.0, Dim::NONE)),
        "bit" | "b" => Some(u(1.0, Dim::NONE)),
        "byte" | "B" => Some(u(8.0, Dim::NONE)),
        "KiB" => Some(u(8.0 * 1024.0, Dim::NONE)),
        "MiB" => Some(u(8.0 * 1024.0 * 1024.0, Dim::NONE)),
        "GiB" => Some(u(8.0 * 1024.0 * 1024.0 * 1024.0, Dim::NONE)),
        "TiB" => Some(u(8.0 * 1024.0_f64.powi(4), Dim::NONE)),
        "1" | "dimensionless" => Some(u(1.0, Dim::NONE)),
        _ => None,
    }
}

fn lookup_unit_with_prefix(token: &str) -> MathResult<UnitDef> {
    if let Some(u) = lookup_base_unit(token) {
        return Ok(u);
    }
    // Check SI prefixes
    let prefixes: [(&str, f64); 17] = [
        ("Q", 1e30), ("R", 1e27), ("Y", 1e24), ("Z", 1e21), ("E", 1e18), ("P", 1e15),
        ("T", 1e12), ("G", 1e9), ("M", 1e6), ("k", 1e3), ("h", 1e2), ("da", 1e1),
        ("d", 1e-1), ("c", 1e-2), ("m", 1e-3), ("u", 1e-6), ("µ", 1e-6),
    ];
    let more_prefixes: [(&str, f64); 4] = [("n", 1e-9), ("p", 1e-12), ("f", 1e-15), ("a", 1e-18)];
    for &(pfx, mult) in prefixes.iter().chain(more_prefixes.iter()) {
        if let Some(rest) = token.strip_prefix(pfx)
            && !rest.is_empty()
            && let Some(base) = lookup_base_unit(rest)
            && base.offset == 0.0
        {
            return Ok(UnitDef {
                scale: base.scale * mult,
                offset: 0.0,
                dim: base.dim,
            });
        }
    }
    Err(MathError::Parse(format!("Unknown physical unit '{token}'.")))
}

/// Parse compound unit expression like `kg*m^2/s^2`, `km/h`, `GeV/c^2`, `m/s^2`.
fn parse_compound_unit(expr: &str) -> MathResult<UnitDef> {
    let trimmed = expr.trim();
    // Single affine temperature unit?
    if let Some(u) = lookup_base_unit(trimmed)
        && u.offset != 0.0
    {
        return Ok(u);
    }

    let mut scale = 1.0_f64;
    let mut dim = Dim::NONE;
    let mut in_denom = false;

    let mut token = String::new();
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0;

    let apply_tok = |tok: &str, denom: bool, sc: &mut f64, dm: &mut Dim| -> MathResult<()> {
        let t = tok.trim();
        if t.is_empty() {
            return Ok(());
        }
        let (unit_part, exp): (&str, i8) = if let Some((u, e)) = t.split_once('^') {
            let p: i8 = e.trim().parse().map_err(|_| MathError::Parse(format!("Invalid unit exponent '{e}'.")))?;
            (u.trim(), p)
        } else {
            (t, 1)
        };
        let eff_exp = if denom { -exp } else { exp };
        let udef = lookup_unit_with_prefix(unit_part)?;
        *sc *= udef.scale.powi(eff_exp as i32);
        *dm = dm.mul(udef.dim.pow(eff_exp));
        Ok(())
    };

    while i < chars.len() {
        match chars[i] {
            '*' | ' ' | '·' => {
                apply_tok(&token, in_denom, &mut scale, &mut dim)?;
                token.clear();
            }
            '/' => {
                apply_tok(&token, in_denom, &mut scale, &mut dim)?;
                token.clear();
                in_denom = true;
            }
            '(' | ')' => {}
            c => token.push(c),
        }
        i += 1;
    }
    apply_tok(&token, in_denom, &mut scale, &mut dim)?;
    Ok(UnitDef { scale, offset: 0.0, dim })
}

pub struct PhysicalConstant {
    pub key: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
    pub value: f64,
    pub uncertainty: f64,
    pub unit: &'static str,
}

pub const CODATA_CONSTANTS: &[PhysicalConstant] = &[
    PhysicalConstant { key: "c", symbol: "c", name: "Speed of light in vacuum", value: 299_792_458.0, uncertainty: 0.0, unit: "m/s" },
    PhysicalConstant { key: "h", symbol: "h", name: "Planck constant", value: 6.626_070_15e-34, uncertainty: 0.0, unit: "J*s" },
    PhysicalConstant { key: "hbar", symbol: "ħ", name: "Reduced Planck constant", value: 1.054_571_817e-34, uncertainty: 0.0, unit: "J*s" },
    PhysicalConstant { key: "G", symbol: "G", name: "Newtonian constant of gravitation", value: 6.674_30e-11, uncertainty: 1.5e-15, unit: "m^3/(kg*s^2)" },
    PhysicalConstant { key: "k_B", symbol: "k_B", name: "Boltzmann constant", value: 1.380_649e-23, uncertainty: 0.0, unit: "J/K" },
    PhysicalConstant { key: "e", symbol: "e", name: "Elementary charge", value: 1.602_176_634e-19, uncertainty: 0.0, unit: "C" },
    PhysicalConstant { key: "N_A", symbol: "N_A", name: "Avogadro constant", value: 6.022_140_76e23, uncertainty: 0.0, unit: "1/mol" },
    PhysicalConstant { key: "R", symbol: "R", name: "Molar gas constant", value: 8.314_462_618, uncertainty: 0.0, unit: "J/(mol*K)" },
    PhysicalConstant { key: "m_e", symbol: "m_e", name: "Electron mass", value: 9.109_383_713_9e-31, uncertainty: 2.8e-40, unit: "kg" },
    PhysicalConstant { key: "m_p", symbol: "m_p", name: "Proton mass", value: 1.672_621_925_95e-27, uncertainty: 5.2e-37, unit: "kg" },
    PhysicalConstant { key: "m_n", symbol: "m_n", name: "Neutron mass", value: 1.674_927_500_56e-27, uncertainty: 8.5e-37, unit: "kg" },
    PhysicalConstant { key: "epsilon_0", symbol: "ε_0", name: "Vacuum electric permittivity", value: 8.854_187_818_8e-12, uncertainty: 1.4e-21, unit: "F/m" },
    PhysicalConstant { key: "mu_0", symbol: "μ_0", name: "Vacuum magnetic permeability", value: 1.256_637_061_27e-6, uncertainty: 2.0e-16, unit: "N/A^2" },
    PhysicalConstant { key: "alpha", symbol: "α", name: "Fine-structure constant", value: 7.297_352_564_3e-3, uncertainty: 1.1e-12, unit: "dimensionless" },
    PhysicalConstant { key: "R_inf", symbol: "R_∞", name: "Rydberg constant", value: 10_973_731.568_157, uncertainty: 1.2e-5, unit: "1/m" },
    PhysicalConstant { key: "a_0", symbol: "a_0", name: "Bohr radius", value: 5.291_772_105_44e-11, uncertainty: 8.2e-21, unit: "m" },
    PhysicalConstant { key: "mu_B", symbol: "μ_B", name: "Bohr magneton", value: 9.274_010_065_7e-24, uncertainty: 2.9e-33, unit: "J/T" },
    PhysicalConstant { key: "sigma_SB", symbol: "σ", name: "Stefan-Boltzmann constant", value: 5.670_374_419e-8, uncertainty: 0.0, unit: "W/(m^2*K^4)" },
    PhysicalConstant { key: "g_0", symbol: "g_0", name: "Standard acceleration of gravity", value: 9.806_65, uncertainty: 0.0, unit: "m/s^2" },
    PhysicalConstant { key: "l_P", symbol: "l_P", name: "Planck length", value: 1.616_255e-35, uncertainty: 1.8e-40, unit: "m" },
    PhysicalConstant { key: "m_P", symbol: "m_P", name: "Planck mass", value: 2.176_434e-8, uncertainty: 2.4e-13, unit: "kg" },
    PhysicalConstant { key: "t_P", symbol: "t_P", name: "Planck time", value: 5.391_247e-44, uncertainty: 6.0e-49, unit: "s" },
    PhysicalConstant { key: "T_P", symbol: "T_P", name: "Planck temperature", value: 1.416_784e32, uncertainty: 1.6e27, unit: "K" },
    PhysicalConstant { key: "AU", symbol: "AU", name: "Astronomical unit", value: 149_597_870_700.0, uncertainty: 0.0, unit: "m" },
    PhysicalConstant { key: "M_sun", symbol: "M_☉", name: "Solar mass", value: 1.988_416e30, uncertainty: 1e26, unit: "kg" },
    PhysicalConstant { key: "R_sun", symbol: "R_☉", name: "Solar radius", value: 6.957e8, uncertainty: 0.0, unit: "m" },
    PhysicalConstant { key: "M_earth", symbol: "M_⊕", name: "Earth mass", value: 5.972_168e24, uncertainty: 1e20, unit: "kg" },
    PhysicalConstant { key: "R_earth", symbol: "R_⊕", name: "Earth equatorial radius", value: 6.378_1e6, uncertainty: 0.0, unit: "m" },
];

pub fn dispatch_units(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "convert" => {
            let val = params["value"].as_f64().ok_or_else(|| MathError::Parse("Provide numeric 'value'.".into()))?;
            let from_s = params["from_unit"].as_str().ok_or_else(|| MathError::Parse("Provide 'from_unit'.".into()))?;
            let to_s = params["to_unit"].as_str().ok_or_else(|| MathError::Parse("Provide 'to_unit'.".into()))?;
            let u1 = parse_compound_unit(from_s)?;
            let u2 = parse_compound_unit(to_s)?;
            if u1.dim != u2.dim {
                return Err(MathError::Dimension(format!(
                    "Incompatible dimensions: '{}' has {} while '{}' has {}.",
                    from_s,
                    u1.dim.format_str(),
                    to_s,
                    u2.dim.format_str()
                )));
            }
            let si_val = val * u1.scale + u1.offset;
            let converted = (si_val - u2.offset) / u2.scale;
            Ok(json!({
                "input": format!("{val} {from_s}"),
                "converted_value": converted,
                "to_unit": to_s,
                "si_value": si_val,
                "dimensions": u1.dim.format_str(),
            }))
        }
        "dimensional_check" => {
            let u1_s = params["unit_a"].as_str().ok_or_else(|| MathError::Parse("Provide 'unit_a'.".into()))?;
            let u1 = parse_compound_unit(u1_s)?;
            if let Some(u2_s) = params["unit_b"].as_str() {
                let u2 = parse_compound_unit(u2_s)?;
                return Ok(json!({
                    "unit_a": u1_s,
                    "dim_a": u1.dim.format_str(),
                    "unit_b": u2_s,
                    "dim_b": u2.dim.format_str(),
                    "compatible": u1.dim == u2.dim,
                    "scale_ratio_a_to_b": if u1.dim == u2.dim { Some(u1.scale / u2.scale) } else { None },
                }));
            }
            Ok(json!({
                "unit": u1_s,
                "dimensions": u1.dim.format_str(),
                "si_scale_factor": u1.scale,
            }))
        }
        "constant" | "constants" => {
            let q = params["name"].as_str().or_else(|| params["query"].as_str()).unwrap_or("").trim();
            if q.is_empty() || q.eq_ignore_ascii_case("all") {
                let list: Vec<Value> = CODATA_CONSTANTS
                    .iter()
                    .map(|c| json!({"key": c.key, "symbol": c.symbol, "name": c.name, "value": c.value, "uncertainty": c.uncertainty, "unit": c.unit}))
                    .collect();
                return Ok(json!({ "count": list.len(), "constants": list }));
            }
            let ql = q.to_lowercase();
            let exact = CODATA_CONSTANTS.iter().find(|c| c.key.to_lowercase() == ql || c.symbol.to_lowercase() == ql);
            if let Some(c) = exact {
                return Ok(json!({
                    "key": c.key,
                    "symbol": c.symbol,
                    "name": c.name,
                    "value": c.value,
                    "uncertainty": c.uncertainty,
                    "unit": c.unit,
                }));
            }
            let matches: Vec<Value> = CODATA_CONSTANTS
                .iter()
                .filter(|c| c.name.to_lowercase().contains(&ql) || c.key.to_lowercase().contains(&ql))
                .map(|c| json!({"key": c.key, "symbol": c.symbol, "name": c.name, "value": c.value, "uncertainty": c.uncertainty, "unit": c.unit}))
                .collect();
            if matches.is_empty() {
                return Err(MathError::Unsupported(format!("No CODATA constant matching '{q}'. Use name='all' to list all.")));
            }
            Ok(json!({ "matches": matches }))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown units_constants operation '{op}'. Supported: convert, dimensional_check, constant."
        ))),
    }
}
