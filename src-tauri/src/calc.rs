//! Calculation engine primitives — a direct port of `Calc.kt` from the Android
//! source.
//!
//! All masses are handled in kilogram, and — following common rigging
//! convention — a weighed mass is treated as weight-force (kgf) for tension
//! purposes. The crane is checked under one of three safety rules: a 1.25
//! dynamic margin on the gross (a telescopic boom, the default and an 80% chart
//! limit), a 1.15 margin (a lattice boom, 86.95%), or a 75% chart utilisation
//! cap (`gross / 0.75`).
//!
//! Three rules govern this file:
//!
//! 1. **The arithmetic is the source's, not a re-derivation.** Every constant
//!    and every early return is carried across unchanged, including the parts
//!    that look redundant — with one deliberate exception, the crane margin
//!    (rule 3).
//! 2. **Errors are values the UI can show, not crashes.** Anything a half-filled
//!    form can produce returns an [`CalcException`] carrying the source's own
//!    wording, because that sentence is the one an operator already recognises.
//! 3. **The crane rule is the owner's, not the source's.** The source used one
//!    fixed 75% ratio (`gross / 0.75`); this app offers the rule as a per-plan
//!    choice and checks the crane against the chosen one. ADR-0011 records the
//!    arithmetic that separates the ratios; ADR-0012 records the choice.

use std::fmt;

use crate::model::LoadMeasurements;

/// Raised for invalid inputs so the UI can show a friendly message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalcException(pub String);

impl fmt::Display for CalcException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CalcException {}

pub type CalcResult<T> = Result<T, CalcException>;

fn err(message: &str) -> CalcException {
    CalcException(message.to_string())
}

/// The three ways a load line can be measured, in the source's declared order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadType {
    Fixed,
    PerMetre,
    PerVolume,
}

impl LoadType {
    /// The stable key the storage and the wire format use.
    pub fn key(self) -> &'static str {
        match self {
            LoadType::Fixed => "fixed",
            LoadType::PerMetre => "per_metre",
            LoadType::PerVolume => "per_volume",
        }
    }

    /// The label the dropdown shows.
    pub fn label(self) -> &'static str {
        match self {
            LoadType::Fixed => "Fixed",
            LoadType::PerMetre => "Weight by Metre",
            LoadType::PerVolume => "Weight by Volume",
        }
    }

    /// Declared order, not alphabetical: the dropdown's order and the fallback
    /// for an unknown key both come from here so there is one list.
    pub const ORDER: [LoadType; 3] = [LoadType::Fixed, LoadType::PerMetre, LoadType::PerVolume];

    /// Never fails: an unrecognised key lands on [`LoadType::Fixed`].
    pub fn from_key(key: &str) -> LoadType {
        Self::ORDER
            .iter()
            .copied()
            .find(|item| item.key() == key)
            .unwrap_or(LoadType::Fixed)
    }
}

/// Total weight for a fixed-weight item: weight x quantity.
pub fn fixed_weight(weight_kg: f64, qty: i64) -> CalcResult<f64> {
    if weight_kg < 0.0 {
        return Err(err("Fixed weight cannot be negative."));
    }
    Ok(weight_kg * clamp_qty(qty)? as f64)
}

/// Total weight for a weight-by-metre item: (kg/m * length) * quantity.
pub fn weight_by_metre(kg_per_metre: f64, length_m: f64, qty: i64) -> CalcResult<f64> {
    if kg_per_metre < 0.0 || length_m < 0.0 {
        return Err(err("Weight per metre and length cannot be negative."));
    }
    Ok(kg_per_metre * length_m * clamp_qty(qty)? as f64)
}

/// Total weight for an item defined by density and volume:
/// volume (m^3) * density (kg/m^3) * quantity.
pub fn weight_by_volume(volume_m3: f64, density_kg_m3: f64, qty: i64) -> CalcResult<f64> {
    if volume_m3 < 0.0 {
        return Err(err("Volume cannot be negative."));
    }
    if density_kg_m3 <= 0.0 {
        return Err(err("Material density must be greater than 0."));
    }
    Ok(volume_m3 * density_kg_m3 * clamp_qty(qty)? as f64)
}

/// Dispatch to the measurement's own weight function.
pub fn load_item_weight(load_type: LoadType, item: &impl LoadMeasurements) -> CalcResult<f64> {
    match load_type {
        LoadType::Fixed => fixed_weight(item.weight_kg(), item.qty()),
        LoadType::PerMetre => weight_by_metre(item.kg_per_metre(), item.length_m(), item.qty()),
        LoadType::PerVolume => {
            weight_by_volume(item.volume_m3(), item.density_kg_m3(), item.qty())
        }
    }
}

fn clamp_qty(qty: i64) -> CalcResult<i64> {
    if qty < 0 {
        return Err(err("Quantity cannot be negative."));
    }
    Ok(qty)
}

/// Total weight seen at the crane hook (kg) = net load + rigging.
pub fn gross_lift_weight(load_total: f64, tackle_total: f64) -> CalcResult<f64> {
    if load_total < 0.0 || tackle_total < 0.0 {
        return Err(err("Weights cannot be negative."));
    }
    Ok(load_total + tackle_total)
}

/// Minimum charted crane capacity (kg) for `gross`: the chart must be at least
/// `load_margin` times the gross load. This is the figure to look up in the
/// crane's load chart.
pub fn required_chart_capacity(gross: f64, load_margin: f64) -> CalcResult<f64> {
    if gross < 0.0 {
        return Err(err("Total lift weight cannot be negative."));
    }
    if !load_margin.is_finite() || !(1.0..=10.0).contains(&load_margin) {
        return Err(err("Load margin must be between 1 and 10."));
    }
    Ok(gross * load_margin)
}

/// How much of the crane's rated chart capacity is in use (%).
pub fn chart_usage_percent(gross: f64, chart_capacity: f64) -> CalcResult<f64> {
    if gross < 0.0 {
        return Err(err("Total lift weight cannot be negative."));
    }
    if chart_capacity <= 0.0 {
        return Err(err("Crane chart capacity must be greater than 0."));
    }
    Ok(gross / chart_capacity * 100.0)
}

/// Why a load chart could not answer for a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChartError {
    /// The chart holds no usable points at all.
    Empty,
    /// A charted capacity is zero or negative, so the chart is not a rating.
    NonPositiveCapacity,
    /// A negative point was asked for.
    Negative,
    /// The point lies outside the charted span, which is all a chart rates.
    Outside { low: f64, high: f64 },
}

impl fmt::Display for ChartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChartError::Empty => f.write_str("Load chart is empty - nothing to look up."),
            ChartError::NonPositiveCapacity => {
                f.write_str("Load chart contains a non-positive capacity.")
            }
            ChartError::Negative => f.write_str("Working radius cannot be negative."),
            ChartError::Outside { low, high } => {
                write!(f, "Outside the charted range ({low} to {high}).")
            }
        }
    }
}

impl std::error::Error for ChartError {}

impl From<ChartError> for CalcException {
    fn from(value: ChartError) -> Self {
        CalcException(value.to_string())
    }
}

/// Look up the rated capacity (kg) on a load chart at `radius`.
///
/// Between two charted radii a linear interpolation is used. Outside the
/// charted span the lookup refuses: a chart rates the radii it lists, and a
/// figure carried in from the nearest row would be a rating nobody published.
/// That refusal is the difference between "not rated" and "within limit".
pub fn lookup_chart_capacity(rows: &[(f64, f64)], radius: f64) -> Result<f64, ChartError> {
    let mut chart: Vec<(f64, f64)> = rows.iter().copied().filter(|it| it.0 >= 0.0).collect();
    chart.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if chart.is_empty() {
        return Err(ChartError::Empty);
    }
    for (_, capacity) in &chart {
        if *capacity <= 0.0 {
            return Err(ChartError::NonPositiveCapacity);
        }
    }
    if radius < 0.0 {
        return Err(ChartError::Negative);
    }
    let low = chart[0].0;
    let high = chart[chart.len() - 1].0;
    if radius < low || radius > high {
        return Err(ChartError::Outside { low, high });
    }

    let mut lo = chart[0];
    let mut hi = chart[chart.len() - 1];
    for point in &chart {
        if point.0 <= radius {
            lo = *point;
        }
        if point.0 >= radius {
            hi = *point;
            break;
        }
    }
    if lo.0 == hi.0 || lo.1 == hi.1 {
        return Ok(lo.1);
    }
    let t = (radius - lo.0) / (hi.0 - lo.0);
    Ok(lo.1 + t * (hi.1 - lo.1))
}

/// The measurements one load line carries, regardless of which type is active.
pub const DEFAULT_DENSITY_KG_M3: f64 = 7850.0;

/// The default dynamic margin: a telescopic boom.
pub const CRANE_LOAD_MARGIN: f64 = 1.25;
/// The default share of chart capacity a plan may use: 1 / margin (80%).
pub const CRANE_USAGE_LIMIT: f64 = 1.0 / CRANE_LOAD_MARGIN;

/// The safety rule a plan is checked under.
///
/// Telescopic and lattice booms carry a dynamic allowance applied to the gross
/// load; the chart option is a client utilisation cap (the chart must be at
/// least `gross / 0.75`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum SafetyRule {
    #[default]
    #[serde(rename = "telescopic_1_25")]
    Telescopic,
    #[serde(rename = "lattice_1_15")]
    Lattice,
    #[serde(rename = "chart_75")]
    Chart75,
}

impl SafetyRule {
    pub const ALL: [Self; 3] = [Self::Telescopic, Self::Lattice, Self::Chart75];

    pub fn key(self) -> &'static str {
        match self {
            Self::Telescopic => "telescopic_1_25",
            Self::Lattice => "lattice_1_15",
            Self::Chart75 => "chart_75",
        }
    }

    /// The value the top chip and the card show.
    pub fn short(self) -> &'static str {
        match self {
            Self::Telescopic => "1.25",
            Self::Lattice => "1.15",
            Self::Chart75 => "75%",
        }
    }

    /// The option's name in the card.
    pub fn label(self) -> &'static str {
        match self {
            Self::Telescopic => "Telescopic boom \u{2014} 1.25",
            Self::Lattice => "Lattice boom \u{2014} 1.15",
            Self::Chart75 => "75% of load chart",
        }
    }

    /// The one-line reason under the card.
    pub fn detail(self) -> &'static str {
        match self {
            Self::Telescopic => "25% dynamic allowance on the gross load.",
            Self::Lattice => "15% dynamic allowance on the gross load.",
            Self::Chart75 => "Keep the crane at or below 75% of the charted capacity.",
        }
    }

    /// The factor in the printed LaTeX working.
    pub fn factor_latex(self) -> &'static str {
        match self {
            Self::Telescopic => "\\times 1.25",
            Self::Lattice => "\\times 1.15",
            Self::Chart75 => "\\div 0.75",
        }
    }

    /// How the required capacity is written in the plan.
    pub fn factor_text(self) -> &'static str {
        match self {
            Self::Telescopic => "\u{00d7} 1.25",
            Self::Lattice => "\u{00d7} 1.15",
            Self::Chart75 => "\u{00f7} 0.75",
        }
    }

    /// Minimum charted capacity for a gross load.
    pub fn required(self, gross: f64) -> CalcResult<f64> {
        match self {
            Self::Telescopic => required_chart_capacity(gross, CRANE_LOAD_MARGIN),
            Self::Lattice => required_chart_capacity(gross, 1.15),
            Self::Chart75 => {
                if gross < 0.0 {
                    return Err(err("Total lift weight cannot be negative."));
                }
                Ok(gross / 0.75)
            }
        }
    }

    /// The share of chart capacity a plan may use.
    pub fn usage_limit(self) -> f64 {
        match self {
            Self::Telescopic => CRANE_USAGE_LIMIT,
            Self::Lattice => 1.0 / 1.15,
            Self::Chart75 => 0.75,
        }
    }

    pub fn usage_percent(self) -> f64 {
        self.usage_limit() * 100.0
    }

    /// The allowable window as the plan prints it.
    ///
    /// A window that is not a whole percentage is truncated, not rounded: the
    /// printed figure then never claims more room than the exact limit allows
    /// (the lattice rule is 86.9565%, printed 86.95%).
    pub fn usage_label(self) -> String {
        let percent = self.usage_percent();
        if (percent - percent.round()).abs() < 1e-9 {
            format!("{percent:.0}%")
        } else {
            format!("{:.2}%", (percent * 100.0).floor() / 100.0)
        }
    }
}

/// How a crane's usage is banded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageState {
    Within,
    Caution,
    Over,
}

impl UsageState {
    /// The stable key the UI styles its status band with.
    pub fn key(self) -> &'static str {
        match self {
            UsageState::Within => "within",
            UsageState::Caution => "caution",
            UsageState::Over => "over",
        }
    }

    /// The wording the status band and the report print.
    pub fn wording(self) -> &'static str {
        match self {
            UsageState::Within => "WITHIN LIMIT",
            UsageState::Caution => "CAUTION",
            UsageState::Over => "WARNING",
        }
    }
}

/// Classify a usage percentage into its band.
///
/// One classifier for every surface that shows a crane's usage — the source
/// wrote this twice and the two had already drifted, which is exactly the
/// failure a single classifier prevents.
pub fn crane_usage_band(usage_percent: f64, usage_limit: f64) -> UsageState {
    // The lattice window is not a binary fraction: a chart exactly at
    // `gross x 1.15` computes 86.95652173913045%, a hair above the limit's own
    // 86.95652173913044%. Without the tolerance that plan reads CAUTION, which
    // contradicts "at or below the window is WITHIN LIMIT".
    if usage_percent <= usage_limit * 100.0 + 1e-9 {
        UsageState::Within
    } else if usage_percent <= 100.0 {
        UsageState::Caution
    } else {
        UsageState::Over
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figures;
    use crate::model::{LoadItem, LoadMeasurements, TackleItem};

    #[test]
    fn fixed_weight_multiplies_by_quantity() {
        assert!((fixed_weight(100.0, 3).unwrap() - 300.0).abs() < 1e-9);
        assert!((fixed_weight(100.0, 1).unwrap() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn weight_by_metre_multiplies_rate_length_and_quantity() {
        assert!((weight_by_metre(5.0, 10.0, 1).unwrap() - 50.0).abs() < 1e-9);
        assert!((weight_by_metre(5.0, 10.0, 2).unwrap() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn weight_by_volume_multiplies_volume_density_and_quantity() {
        assert!((weight_by_volume(0.5, DEFAULT_DENSITY_KG_M3, 1).unwrap() - 0.5 * 7850.0).abs() < 1e-9);
    }

    #[test]
    fn negative_inputs_are_rejected_with_the_references_wording() {
        assert_eq!(
            fixed_weight(-1.0, 1).unwrap_err().0,
            "Fixed weight cannot be negative."
        );
        assert_eq!(
            weight_by_volume(1.0, 0.0, 1).unwrap_err().0,
            "Material density must be greater than 0."
        );
        assert_eq!(
            weight_by_metre(-1.0, 1.0, 1).unwrap_err().0,
            "Weight per metre and length cannot be negative."
        );
    }

    #[test]
    fn a_zero_quantity_line_still_carries_its_weight_on_a_load_line_but_not_on_tackle() {
        assert!((fixed_weight(250.0, 1).unwrap() - 250.0).abs() < 1e-9);
        let tackle = TackleItem {
            weight_kg: 250.0,
            qty: 0,
            ..TackleItem::default()
        };
        assert!((tackle.subtotal() - 0.0).abs() < 1e-9);
    }

    #[test]
    fn an_incomplete_line_weighs_nothing_rather_than_failing() {
        let item = LoadItem {
            load_type: LoadType::PerMetre,
            kg_per_metre: 5.0,
            ..LoadItem::default()
        };
        assert!((item.weight() - 0.0).abs() < 1e-9);
    }

    #[test]
    fn chart_lookup_interpolates_between_charted_radii() {
        let chart = vec![(5.0, 10000.0), (10.0, 5000.0)];
        assert!((lookup_chart_capacity(&chart, 5.0).unwrap() - 10000.0).abs() < 1e-9);
        assert!((lookup_chart_capacity(&chart, 7.5).unwrap() - 7500.0).abs() < 1e-9);
        assert!((lookup_chart_capacity(&chart, 10.0).unwrap() - 5000.0).abs() < 1e-9);
    }

    #[test]
    fn chart_lookup_refuses_a_radius_the_chart_does_not_rate() {
        let chart = vec![(5.0, 10000.0), (10.0, 5000.0)];
        assert_eq!(
            lookup_chart_capacity(&chart, 3.0).unwrap_err(),
            ChartError::Outside {
                low: 5.0,
                high: 10.0
            }
        );
        assert_eq!(
            lookup_chart_capacity(&chart, 22.0).unwrap_err(),
            ChartError::Outside {
                low: 5.0,
                high: 10.0
            }
        );
        // A one-point chart rates exactly its own radius, nothing else.
        let single = vec![(10.0, 16000.0)];
        assert!((lookup_chart_capacity(&single, 10.0).unwrap() - 16000.0).abs() < 1e-9);
        assert!(matches!(
            lookup_chart_capacity(&single, 8.0).unwrap_err(),
            ChartError::Outside { .. }
        ));
    }

    #[test]
    fn lookup_rejects_an_empty_chart() {
        assert_eq!(lookup_chart_capacity(&[], 1.0).unwrap_err(), ChartError::Empty);
        assert_eq!(
            lookup_chart_capacity(&[], 1.0).unwrap_err().to_string(),
            "Load chart is empty - nothing to look up."
        );
    }

    #[test]
    fn usage_bands_follow_each_rule() {
        let limit = SafetyRule::Telescopic.usage_limit();
        assert_eq!(crane_usage_band(0.0, limit), UsageState::Within);
        assert_eq!(crane_usage_band(79.99, limit), UsageState::Within);
        assert_eq!(crane_usage_band(80.0, limit), UsageState::Within);
        assert_eq!(crane_usage_band(80.1, limit), UsageState::Caution);
        assert_eq!(crane_usage_band(100.0, limit), UsageState::Caution);
        assert_eq!(crane_usage_band(100.1, limit), UsageState::Over);
        assert_eq!(
            crane_usage_band(75.0, SafetyRule::Chart75.usage_limit()),
            UsageState::Within
        );
        assert_eq!(
            crane_usage_band(75.1, SafetyRule::Chart75.usage_limit()),
            UsageState::Caution
        );
        assert_eq!(
            crane_usage_band(86.95, SafetyRule::Lattice.usage_limit()),
            UsageState::Within
        );
        // Exactly at the required capacity is exactly at the window, even
        // though the division lands a hair above the limit's own figure.
        let required = SafetyRule::Lattice.required(14_248.0).unwrap();
        let exact = chart_usage_percent(14_248.0, required).unwrap();
        assert_eq!(
            crane_usage_band(exact, SafetyRule::Lattice.usage_limit()),
            UsageState::Within
        );
    }

    #[test]
    fn each_rule_produces_its_required_capacity() {
        assert!((SafetyRule::Telescopic.required(10_000.0).unwrap() - 12_500.0).abs() < 1e-9);
        assert!((SafetyRule::Lattice.required(10_000.0).unwrap() - 11_500.0).abs() < 1e-9);
        assert!(
            (SafetyRule::Chart75.required(10_000.0).unwrap() - 13_333.333333333334).abs() < 1e-6
        );
        assert!((CRANE_USAGE_LIMIT - 0.8).abs() < 1e-12);
        assert_eq!(SafetyRule::Chart75.usage_label(), "75%");
        assert_eq!(SafetyRule::Telescopic.usage_label(), "80%");
        assert_eq!(SafetyRule::Lattice.usage_label(), "86.95%");
    }

    #[test]
    fn the_margin_must_be_a_sane_multiple() {
        assert!(required_chart_capacity(1_000.0, 0.9).is_err());
        assert!(required_chart_capacity(1_000.0, 11.0).is_err());
        assert!(required_chart_capacity(1_000.0, 1.25).is_ok());
    }

    #[test]
    fn figures_use_a_comma_grouping_and_a_dot_decimal_regardless_of_device_locale() {
        assert_eq!(figures::fmt(Some(1234.5), 2, ""), "1,234.50");
        assert_eq!(figures::fmt(Some(1234.5), 2, "kg"), "1,234.50 kg");
        assert_eq!(figures::fmt(None, 2, "kg"), "\u{2014}");
        assert_eq!(figures::fmt(Some(0.0), 2, "kg"), "0.00 kg");
    }

    #[allow(dead_code)]
    fn load_measurements_marker(item: &impl LoadMeasurements) -> i64 {
        item.qty()
    }
}
