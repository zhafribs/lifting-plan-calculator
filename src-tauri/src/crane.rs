//! The Crane tab's inputs and its calculation, ported from `Crane.kt`.
//!
//! **Two charts are looked up and one wins.** `rows` is the *manual entry* —
//! one charted point. `chart_points` is a workbook's own points, empty for a
//! chart typed by hand. They are looked up separately and the winner is chosen
//! by the source's own rule, not by whichever was filled in last.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::calc::{self, CalcException, SafetyRule, UsageState};
use crate::figures::fmt;

/// A crane input that cannot be solved, in words an operator can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraneInputException(pub String);

impl fmt::Display for CraneInputException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CraneInputException {}

impl From<CalcException> for CraneInputException {
    fn from(value: CalcException) -> Self {
        CraneInputException(value.0)
    }
}

/// The manual chart row's own columns, in the source's order and with its own
/// captions: radius (m), rated load (kg), boom angle (deg), boom length (m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartColumn {
    pub key: &'static str,
    pub caption: &'static str,
    pub unit: &'static str,
    pub decimals: usize,
    pub min: f64,
    pub max: f64,
}

pub const COLUMN_RADIUS: ChartColumn = ChartColumn {
    key: "radius",
    caption: "Radius",
    unit: "m",
    decimals: 2,
    min: 0.0,
    max: 200.0,
};
pub const COLUMN_CAPACITY: ChartColumn = ChartColumn {
    key: "capacity",
    caption: "Rated Load",
    unit: "kg",
    decimals: 0,
    min: 0.0,
    max: 1.0e7,
};
pub const COLUMN_ANGLE: ChartColumn = ChartColumn {
    key: "angle",
    caption: "Boom Angle",
    unit: "deg",
    decimals: 1,
    min: 0.0,
    max: 90.0,
};
pub const COLUMN_BOOM: ChartColumn = ChartColumn {
    key: "boom",
    caption: "Boom Length",
    unit: "m",
    decimals: 2,
    min: 0.0,
    max: 200.0,
};

pub const CHART_COLUMNS: [ChartColumn; 4] = [
    COLUMN_RADIUS,
    COLUMN_CAPACITY,
    COLUMN_ANGLE,
    COLUMN_BOOM,
];

/// One line of the load chart entered by hand.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartRow {
    pub radius: f64,
    pub capacity: f64,
    pub angle: f64,
    pub boom: f64,
}

impl Default for ChartRow {
    fn default() -> Self {
        Self {
            radius: 0.0,
            capacity: 0.0,
            angle: 0.0,
            boom: 0.0,
        }
    }
}

impl ChartRow {
    /// `(radius, capacity)` for the lookup, or None for a row not in use.
    ///
    /// A row is in use when both a radius and a capacity are entered. A
    /// half-filled row is not an error and not a zero-capacity chart point: it
    /// is a line the operator has not finished, and treating it as a charted
    /// value at 0 kg would fail the whole lift for a row still being typed.
    pub fn pair(&self) -> Option<(f64, f64)> {
        if self.radius > 0.0 && self.capacity > 0.0 {
            Some((self.radius, self.capacity))
        } else {
            None
        }
    }
}

/// One jib table a workbook offers, as a (jib length, offset angle) pair.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JibOption {
    pub length: f64,
    pub offset: f64,
}

/// The tab's whole input surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CraneInputs {
    pub name: String,
    /// The crane's rated capacity in tonnes. Published on the plan's header;
    /// the check itself is taken against the *load chart* figure at the working
    /// radius, which is the rating that applies at that configuration.
    pub capacity_t: f64,
    /// The manual entry: one row.
    pub rows: Vec<ChartRow>,
    /// A workbook's charted points at `chart_boom`. Empty for a hand-typed chart.
    pub chart_points: Vec<(f64, f64)>,
    pub working_radius: f64,
    /// `""` for a chart typed by hand, `"excel"` for one read from a workbook.
    pub chart_source: String,
    /// The workbook's display name as the picker reported it, or empty.
    pub chart_name: String,
    /// The composed label the report prints: the name, the unit the capacities
    /// are in, and which boom column was read.
    pub chart_label: String,
    /// The boom lengths the operator may switch between, in workbook order.
    pub chart_booms: Vec<f64>,
    pub chart_boom: Option<f64>,
    /// The radii charted at `chart_boom`, ascending: what the radius dropdown
    /// offers.
    pub chart_radii: Vec<f64>,
    /// The crane location on the axis as the new-format workbook records it
    /// ("Crane location on axis (X, Y)"). None for every other workbook, and
    /// None is what keeps the Graph tab self-contained.
    pub chart_position: Option<(f64, f64)>,
    /// The jib tables the workbook offers, as (length, offset) pairs.
    pub chart_jibs: Vec<JibOption>,
    /// Which configuration the jib chart is checked at: `"boom"` (or empty)
    /// for the main boom alone, `"boom_jib"`, `"boom_ext_jib"`.
    pub jib_config: String,
    /// The selected jib column: length and offset angle.
    pub jib_length: Option<f64>,
    pub jib_offset: Option<f64>,
    /// The selected jib column's chart, as (boom angle, capacity kg) points.
    pub chart_jib_points: Vec<(f64, f64)>,
    /// The boom angle the Graph tab publishes, in degrees from horizontal.
    pub boom_angle_deg: Option<f64>,
}

impl Default for CraneInputs {
    fn default() -> Self {
        Self {
            name: String::new(),
            capacity_t: 0.0,
            rows: vec![ChartRow::default()],
            chart_points: Vec::new(),
            working_radius: 0.0,
            chart_source: String::new(),
            chart_name: String::new(),
            chart_label: String::new(),
            chart_booms: Vec::new(),
            chart_boom: None,
            chart_radii: Vec::new(),
            chart_position: None,
            chart_jibs: Vec::new(),
            jib_config: String::new(),
            jib_length: None,
            jib_offset: None,
            chart_jib_points: Vec::new(),
            boom_angle_deg: None,
        }
    }
}

impl CraneInputs {
    /// Whether a jib configuration is selected (not the main boom alone).
    pub fn jib_active(&self) -> bool {
        matches!(self.jib_config.as_str(), "boom_jib" | "boom_ext_jib")
    }

    /// The manual entry's `(radius, capacity)` points, in row order.
    pub fn chart_pairs(&self) -> Vec<(f64, f64)> {
        self.rows.iter().filter_map(ChartRow::pair).collect()
    }

    pub fn filled_rows(&self) -> Vec<ChartRow> {
        self.rows
            .iter()
            .copied()
            .filter(|row| row.pair().is_some())
            .collect()
    }
}

/// The working radius that follows the manual entry, or None to leave it alone.
///
/// Without this the operator types a radius of 12 m into the entry and is shown
/// the capacity at the 16 m the dropdown was left on. That figure *agrees with
/// the dropdown*, so it looks right — which is the whole of the problem.
///
/// A row with a radius but no capacity is not counted: a half-typed entry is a
/// line still being entered, not a radius to move the whole tab to.
pub fn manual_radius(rows: &[ChartRow], current: f64) -> Option<f64> {
    let valid: Vec<f64> = rows
        .iter()
        .filter(|row| row.radius > 0.0 && row.capacity > 0.0)
        .map(|row| row.radius)
        .collect();
    if valid.is_empty() {
        return None;
    }
    if valid.len() == 1 {
        return Some(valid[0]);
    }
    if current <= 0.0 {
        Some(valid[0])
    } else {
        None
    }
}

/// A worked lift: a 90 t crane with one charted point, read at that point.
pub fn example_crane_inputs() -> CraneInputs {
    CraneInputs {
        name: "Kobelco CKE90G-2".to_string(),
        capacity_t: 90.0,
        rows: vec![ChartRow {
            radius: 8.0,
            capacity: 16000.0,
            angle: 48.0,
            boom: 40.0,
        }],
        working_radius: 8.0,
        ..CraneInputs::default()
    }
}

/// The crane's capacity check at the working radius.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraneResult {
    pub crane_name: String,
    pub crane_capacity_t: f64,
    pub crane_capacity_kg: f64,
    pub radius_m: f64,
    pub chart_loaded: bool,
    pub chart_path: Option<String>,
    pub chart_capacity_kg: Option<f64>,
    pub capacity_usage_percent: Option<f64>,
    pub capacity_source: String,
    pub capacity_status: String,
    pub capacity_band: Option<UsageState>,
    pub capacity_colour: String,
    pub boom_m: Option<f64>,
    pub boom_angle_deg: Option<f64>,
    pub chart_rows: usize,
    /// The safety rule the band was computed under.
    pub safety: SafetyRule,
    /// The share of charted capacity the rule allows, as a percentage.
    pub usage_limit_percent: f64,
    /// That window as the screens print it (`80%`, `86.95%`, `75%`).
    pub usage_label: String,
}

/// The band colours, as the source publishes them for the report to reuse.
pub const COLOUR_WITHIN: &str = "#2e7d52";
pub const COLOUR_CAUTION: &str = "#b06a1e";
pub const COLOUR_OVER: &str = "#b23b3b";
/// Body colour for a figure that is not a judgement, as the desktop's neutral.
pub const COLOUR_NEUTRAL: &str = "#2a3347";

/// A chart lookup that words a refusal for the tab and chart that asked.
///
/// A chart rates the points it lists. Saying so — and naming the range — is
/// what keeps "not rated here" from reading like a passed check.
/// The charted angle at or below `angle`, or None when the chart starts above
/// it.
///
/// A jib chart rates discrete boom angles and its capacity rises with the
/// angle, so an angle between two rows must be read at the lower row: the
/// higher row's capacity belongs to a steeper boom and would overstate the
/// lift. The lookup is the conservative counterpart of the chart's own
/// interpolation.
fn charted_angle_below(points: &[(f64, f64)], angle: f64) -> Option<f64> {
    points
        .iter()
        .map(|(charted, _)| *charted)
        .filter(|charted| *charted <= angle + 1e-9)
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
}

fn lookup_rated(
    points: &[(f64, f64)],
    key: f64,
    subject: &str,
    chart: &str,
    unit: &str,
) -> Result<f64, CraneInputException> {
    calc::lookup_chart_capacity(points, key).map_err(|error| match error {
        calc::ChartError::Outside { low, high } => CraneInputException(format!(
            "The {subject} is outside {chart}, which rates {} to {}.",
            fmt(Some(low), 2, unit),
            fmt(Some(high), 2, unit)
        )),
        other => CraneInputException(other.to_string()),
    })
}

/// The crane's capacity check at the working radius.
///
/// The winner of the two charts is chosen by the source's own rule:
/// `use_manual = has_manual and (not from_excel or no_workbook_points) and
/// manual_capacity is not None`. Here `chart_source` *is* the flag — `"excel"`
/// means the workbook is in charge and the manual entry is a mirror of it,
/// anything else means the operator's own line is the chart.
pub fn solve_crane(inputs: &CraneInputs, gross: f64) -> Result<CraneResult, CraneInputException> {
    solve_crane_with(inputs, gross, SafetyRule::default())
}

pub fn solve_crane_with(
    inputs: &CraneInputs,
    gross: f64,
    safety: SafetyRule,
) -> Result<CraneResult, CraneInputException> {
    if gross < 0.0 {
        return Err(CraneInputException(
            "The lift weight cannot be negative.".to_string(),
        ));
    }

    let capacity_kg = if inputs.capacity_t > 0.0 {
        inputs.capacity_t * 1000.0
    } else {
        0.0
    };
    let radius = inputs.working_radius;

    // Only the chart in charge is read. A leftover copy of the other one must
    // not answer, and must not refuse a radius the operator's own chart rates.
    let manual_in_charge = inputs.chart_source != "excel" || inputs.chart_points.is_empty();

    // The workbook at the working radius.
    let mut chart_capacity: Option<f64> = None;
    if !manual_in_charge && radius > 0.0 {
        chart_capacity = Some(lookup_rated(
            &inputs.chart_points,
            radius,
            "working radius",
            "the load chart",
            "m",
        )?);
    }

    let manual_pairs = inputs.chart_pairs();
    // The radius looked up at: the working radius, or the manual entry's own
    // first radius when there is none.
    let effective_radius = if radius > 0.0 {
        radius
    } else {
        manual_pairs.first().map(|pair| pair.0).unwrap_or(0.0)
    };

    // The manual entry is only read when it can be the chart in charge. A
    // mirror row of the workbook is not a rating of its own, so it must not
    // refuse a radius the workbook is about to answer.
    let mut manual_capacity: Option<f64> = None;
    if manual_in_charge && !manual_pairs.is_empty() && effective_radius > 0.0 {
        manual_capacity = Some(lookup_rated(
            &manual_pairs,
            effective_radius,
            "working radius",
            "the manual chart",
            "m",
        )?);
    }

    let use_manual = manual_in_charge && manual_capacity.is_some();
    if use_manual {
        chart_capacity = manual_capacity;
    }

    // The boom angle: the Graph tab's published figure when there is one, else
    // the angle the assembly geometry implies for the working radius (so a jib
    // chart can be checked before the graph is opened), else the manual row's
    // own angle — the original behaviour.
    let published_angle = inputs.boom_angle_deg.filter(|angle| *angle > 0.0);
    let implied_angle = if inputs.chart_position.is_some() {
        implied_boom_angle(inputs, effective_radius)
    } else {
        None
    };
    let boom_angle = published_angle
        .or(implied_angle)
        .or_else(|| manual_angle(effective_radius, &inputs.rows));

    // A jib configuration is checked against the workbook's jib table at the
    // boom angle, and that table replaces the main-boom chart entirely: a
    // radius lookup would read a column that no longer applies once a jib is
    // fitted. With no angle yet there is nothing honest to publish.
    if inputs.jib_active() && inputs.chart_source == "excel" && !inputs.chart_jib_points.is_empty()
    {
        chart_capacity = match boom_angle {
            // The table is written at discrete boom angles and its capacity
            // rises with the angle, so an angle between rows is read at the
            // next **lower** row: the higher row would claim capacity the
            // lift cannot have. Below the first row there is no conservative
            // one, and the lookup reports the angle as outside the chart.
            Some(angle) => {
                let lookup = charted_angle_below(&inputs.chart_jib_points, angle).unwrap_or(angle);
                Some(lookup_rated(
                    &inputs.chart_jib_points,
                    lookup,
                    "boom angle",
                    "the jib chart",
                    "\u{00b0}",
                )?)
            }
            None => None,
        };
    }

    let usage = match (chart_capacity, gross > 0.0) {
        (Some(capacity), true) => Some(
            calc::chart_usage_percent(gross, capacity).map_err(|exc| CraneInputException(exc.0))?,
        ),
        _ => None,
    };

    let mut band: Option<UsageState> = None;
    // A workbook that is loaded but has nothing at this boom is not the same
    // as no chart at all, and the operator needs the difference.
    let mut status = if inputs.chart_source == "excel" {
        "No charted capacity for this boom \u{2014} pick another boom.".to_string()
    } else {
        "Enter the load chart to check capacity.".to_string()
    };
    let mut colour = COLOUR_NEUTRAL.to_string();
    if let Some(usage) = usage {
        let state = calc::crane_usage_band(usage, safety.usage_limit());
        band = Some(state);
        status = format!(
            "{} \u{2014} {}% of chart capacity at working radius",
            state.wording(),
            fmt(Some(usage), 2, "")
        );
        colour = match state {
            UsageState::Within => COLOUR_WITHIN,
            UsageState::Caution => COLOUR_CAUTION,
            UsageState::Over => COLOUR_OVER,
        }
        .to_string();
    } else if chart_capacity.is_some() && gross <= 0.0 {
        status = "Enter the lift weight to check capacity.".to_string();
    }

    Ok(CraneResult {
        safety,
        usage_limit_percent: safety.usage_percent(),
        usage_label: safety.usage_label(),
        crane_name: inputs.name.clone(),
        crane_capacity_t: inputs.capacity_t,
        crane_capacity_kg: capacity_kg,
        radius_m: if inputs.jib_active() {
            // A jib chart is read at the boom angle: the working radius is the
            // assembly's reach at that angle, measured from the x = 0 axis.
            boom_angle
                .and_then(|angle| assembly_radius(inputs, angle))
                .unwrap_or(effective_radius)
        } else {
            effective_radius
        },
        // True whenever *either* chart holds a point, so "loaded" keeps meaning
        // "there is something to look up" rather than "from Excel".
        chart_loaded: !manual_pairs.is_empty() || !inputs.chart_points.is_empty(),
        chart_path: if inputs.chart_label.is_empty() {
            None
        } else {
            Some(inputs.chart_label.clone())
        },
        chart_capacity_kg: chart_capacity,
        capacity_usage_percent: usage,
        capacity_source: if use_manual {
            "Manual chart".to_string()
        } else if inputs.chart_source == "excel" && chart_capacity.is_some() {
            "Excel chart".to_string()
        } else {
            String::new()
        },
        capacity_status: status,
        capacity_band: band,
        capacity_colour: colour,
        // The boom follows the same rule the capacity does: whichever chart is
        // in charge supplies it. Both the angle and the boom are read from the
        // manual row, which is the phone's deliberate divergence from the older
        // desktop build.
        boom_m: if use_manual {
            manual_boom(effective_radius, &inputs.rows)
        } else {
            inputs.chart_boom
        },
        boom_angle_deg: boom_angle,
        chart_rows: if use_manual {
            manual_pairs.len()
        } else {
            inputs.chart_points.len()
        },
    })
}

/// The boom angle that places the hook at the chart's `radius`, from the
/// assembly geometry. This is the same figure the Graph tab draws, solved from
/// the crane tab's own inputs.
///
/// Two conventions the workbook fixes:
///
///  * the radius is measured from the **x = 0 axis**, not from the crane, so
///    the horizontal reach from the crane is the radius less its own X;
///  * the jib offset is **clockwise** from the boom axis (a positive offset
///    lowers the jib), so the offset vector's vertical part is negative.
///
/// The upper solution is taken: the hook above the pivot. None when there is
/// no boom, no radius, or the radius sits behind the crane.
pub fn implied_boom_angle(inputs: &CraneInputs, radius: f64) -> Option<f64> {
    if radius <= 0.0 {
        return None;
    }
    let boom = inputs.chart_boom?;
    if boom <= 0.0 {
        return None;
    }
    let crane_x = inputs.chart_position.map(|(x, _)| x).unwrap_or(0.0);
    let reach = radius - crane_x;
    if reach <= 0.0 {
        return None;
    }
    let (jib, offset) = if inputs.jib_active() {
        (
            inputs.jib_length.unwrap_or(0.0),
            inputs.jib_offset.unwrap_or(0.0),
        )
    } else {
        (0.0, 0.0)
    };
    let offset_rad = offset.to_radians();
    let vx = boom + jib * offset_rad.cos();
    let vy = -jib * offset_rad.sin();
    let envelope = (vx * vx + vy * vy).sqrt();
    if envelope <= 0.0 {
        return None;
    }
    let ratio = (reach / envelope).clamp(0.0, 1.0);
    let base = vy.atan2(vx).to_degrees();
    Some((ratio.acos().to_degrees() - base).clamp(0.0, 90.0))
}

/// The working radius the assembly reaches at `angle`, measured from the
/// x = 0 axis. The forward partner of [`implied_boom_angle`], used by the jib
/// charts: their input is the boom angle, so the radius follows.
pub fn assembly_radius(inputs: &CraneInputs, angle: f64) -> Option<f64> {
    let boom = inputs.chart_boom?;
    if boom <= 0.0 {
        return None;
    }
    let (jib, offset) = if inputs.jib_active() {
        (
            inputs.jib_length.unwrap_or(0.0),
            inputs.jib_offset.unwrap_or(0.0),
        )
    } else {
        (0.0, 0.0)
    };
    let a = angle.to_radians();
    let o = offset.to_radians();
    let reach = boom * a.cos() + jib * (a - o).cos();
    let crane_x = inputs.chart_position.map(|(x, _)| x).unwrap_or(0.0);
    Some(crane_x + reach)
}

/// The boom angle of the manual row nearest `radius`.
///
/// Zero is "not entered", not "0 degrees", and a report row reading `0.0 deg`
/// beside a blank angle box would be the app inventing a figure.
pub fn manual_angle(radius: f64, rows: &[ChartRow]) -> Option<f64> {
    let usable: Vec<&ChartRow> = rows.iter().filter(|row| row.pair().is_some()).collect();
    if usable.is_empty() || radius <= 0.0 {
        return None;
    }
    let nearest = usable
        .iter()
        .min_by(|a, b| {
            (a.radius - radius)
                .abs()
                .partial_cmp(&(b.radius - radius).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
    if nearest.angle != 0.0 {
        Some(nearest.angle)
    } else {
        None
    }
}

/// The boom length of the manual row nearest `radius`, or None when none is set.
pub fn manual_boom(radius: f64, rows: &[ChartRow]) -> Option<f64> {
    let usable: Vec<&ChartRow> = rows.iter().filter(|row| row.pair().is_some()).collect();
    if usable.is_empty() || radius <= 0.0 {
        return None;
    }
    let nearest = usable
        .iter()
        .min_by(|a, b| {
            (a.radius - radius)
                .abs()
                .partial_cmp(&(b.radius - radius).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
    if nearest.boom != 0.0 {
        Some(nearest.boom)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worked_example_publishes_the_references_own_figures() {
        let result = solve_crane(&example_crane_inputs(), 2000.0).unwrap();
        assert_eq!(result.crane_name, "Kobelco CKE90G-2");
        assert!((result.crane_capacity_t - 90.0).abs() < 1e-9);
        assert!((result.crane_capacity_kg - 90000.0).abs() < 1e-9);
        assert!((result.radius_m - 8.0).abs() < 1e-9);
        assert!(result.chart_loaded);
        assert_eq!(result.chart_path, None);
        assert!((result.chart_capacity_kg.unwrap() - 16000.0).abs() < 1e-9);
        assert!((result.capacity_usage_percent.unwrap() - 12.5).abs() < 1e-9);
        assert_eq!(result.capacity_source, "Manual chart");
        assert_eq!(
            result.capacity_status,
            "WITHIN LIMIT \u{2014} 12.50% of chart capacity at working radius"
        );
        assert_eq!(result.capacity_band, Some(UsageState::Within));
        assert_eq!(result.capacity_colour, "#2e7d52");
        assert!((result.boom_m.unwrap() - 40.0).abs() < 1e-9);
        assert!((result.boom_angle_deg.unwrap() - 48.0).abs() < 1e-9);
        assert_eq!(result.chart_rows, 1);
    }

    #[test]
    fn an_empty_boom_says_so_instead_of_asking_for_the_chart() {
        let inputs = CraneInputs {
            chart_source: "excel".to_string(),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert_eq!(result.chart_capacity_kg, None);
        assert_eq!(
            result.capacity_status,
            "No charted capacity for this boom \u{2014} pick another boom."
        );
    }

    #[test]
    fn a_workbook_is_interpolated_and_wins_when_the_operator_has_not_typed_in_the_entry() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (10.0, 5000.0)],
            working_radius: 7.5,
            chart_source: "excel".to_string(),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert!((result.chart_capacity_kg.unwrap() - 7500.0).abs() < 1e-9);
        assert!((result.capacity_usage_percent.unwrap() - 26.666666666666668).abs() < 1e-9);
        assert_eq!(result.capacity_source, "Excel chart");
        assert_eq!(result.capacity_band, Some(UsageState::Within));
        assert_eq!(result.chart_rows, 2);
    }

    #[test]
    fn excel_only_wins_when_a_capacity_was_actually_found_at_the_radius() {
        let inputs = CraneInputs {
            rows: vec![ChartRow {
                radius: 12.0,
                capacity: 8000.0,
                ..ChartRow::default()
            }],
            chart_points: vec![(5.0, 10000.0), (10.0, 5000.0)],
            working_radius: 7.5,
            chart_source: "excel".to_string(),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert_eq!(result.capacity_source, "Excel chart");
        assert!((result.chart_capacity_kg.unwrap() - 7500.0).abs() < 1e-9);
    }

    #[test]
    fn the_manual_entry_is_the_chart_when_no_workbook_is_in_charge() {
        let inputs = CraneInputs {
            rows: vec![ChartRow {
                radius: 12.0,
                capacity: 8000.0,
                ..ChartRow::default()
            }],
            chart_points: vec![(5.0, 10000.0), (10.0, 5000.0)],
            working_radius: 12.0,
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert_eq!(result.capacity_source, "Manual chart");
        assert!((result.chart_capacity_kg.unwrap() - 8000.0).abs() < 1e-9);
        assert_eq!(result.chart_rows, 1);
    }

    #[test]
    fn a_negative_lift_weight_is_refused_with_the_references_wording() {
        assert_eq!(
            solve_crane(&example_crane_inputs(), -1.0).unwrap_err().0,
            "The lift weight cannot be negative."
        );
    }

    #[test]
    fn an_empty_chart_reports_that_there_is_nothing_to_check_against() {
        let result = solve_crane(&CraneInputs::default(), 2000.0).unwrap();
        assert!(!result.chart_loaded);
        assert_eq!(result.chart_capacity_kg, None);
        assert_eq!(result.capacity_usage_percent, None);
        assert_eq!(result.capacity_status, "Enter the load chart to check capacity.");
    }

    #[test]
    fn the_working_radius_follows_a_single_complete_entry_and_ignores_a_half_typed_one() {
        let rows = vec![ChartRow {
            radius: 12.0,
            capacity: 8000.0,
            ..ChartRow::default()
        }];
        assert!((manual_radius(&rows, 0.0).unwrap() - 12.0).abs() < 1e-9);
        assert_eq!(
            manual_radius(
                &[ChartRow {
                    radius: 12.0,
                    ..ChartRow::default()
                }],
                0.0
            ),
            None
        );
        assert_eq!(manual_radius(&[ChartRow::default()], 0.0), None);
    }

    #[test]
    fn a_zero_boom_angle_is_not_entered_rather_than_zero_degrees() {
        assert_eq!(
            manual_angle(
                10.0,
                &[ChartRow {
                    radius: 10.0,
                    capacity: 100.0,
                    ..ChartRow::default()
                }]
            ),
            None
        );
    }

    #[test]
    fn manual_radius_only_fills_an_unset_current() {
        let rows = vec![
            ChartRow {
                radius: 10.0,
                capacity: 5000.0,
                ..ChartRow::default()
            },
            ChartRow {
                radius: 16.0,
                capacity: 3000.0,
                ..ChartRow::default()
            },
        ];
        assert_eq!(manual_radius(&rows, 0.0), Some(10.0));
        assert_eq!(manual_radius(&rows, 14.0), None);
    }

    #[test]
    fn a_hand_typed_line_carries_all_four_of_its_columns_into_the_result() {
        let inputs = CraneInputs {
            name: "tadano".to_string(),
            capacity_t: 20.0,
            rows: vec![ChartRow {
                radius: 10.0,
                capacity: 1600.0,
                angle: 48.0,
                boom: 31.0,
            }],
            working_radius: 10.0,
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 500.0).unwrap();
        assert!((result.boom_m.unwrap() - 31.0).abs() < 1e-9);
        assert!((result.boom_angle_deg.unwrap() - 48.0).abs() < 1e-9);
        assert!((result.chart_capacity_kg.unwrap() - 1600.0).abs() < 1e-9);
        assert!((result.radius_m - 10.0).abs() < 1e-9);
        assert_eq!(result.capacity_source, "Manual chart");
    }

    #[test]
    fn the_boom_is_looked_up_at_the_same_radius_the_rest_of_the_row_is_read_at() {
        let inputs = CraneInputs {
            rows: vec![
                ChartRow {
                    radius: 6.0,
                    capacity: 9000.0,
                    boom: 20.0,
                    ..ChartRow::default()
                },
                ChartRow {
                    radius: 10.0,
                    capacity: 1600.0,
                    boom: 31.0,
                    ..ChartRow::default()
                },
            ],
            working_radius: 0.0,
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 500.0).unwrap();
        assert!((result.radius_m - 6.0).abs() < 1e-9);
        assert!((result.boom_m.unwrap() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_workbook_supplies_the_boom_when_it_is_the_chart_in_charge() {
        let inputs = CraneInputs {
            name: "Kobelco CKE90G-2".to_string(),
            capacity_t: 90.0,
            rows: vec![ChartRow {
                radius: 10.0,
                capacity: 16000.0,
                boom: 40.0,
                ..ChartRow::default()
            }],
            working_radius: 10.0,
            chart_source: "excel".to_string(),
            chart_points: vec![(10.0, 16000.0)],
            chart_boom: Some(40.0),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert!((result.boom_m.unwrap() - 40.0).abs() < 1e-9);
        assert_eq!(result.capacity_source, "Excel chart");
    }

    #[test]
    fn an_unset_boom_is_absent_rather_than_zero_metres() {
        let inputs = CraneInputs {
            rows: vec![ChartRow {
                radius: 10.0,
                capacity: 1600.0,
                angle: 48.0,
                ..ChartRow::default()
            }],
            working_radius: 10.0,
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 500.0).unwrap();
        assert_eq!(result.boom_m, None);
        assert!((result.boom_angle_deg.unwrap() - 48.0).abs() < 1e-9);
    }

    #[test]
    fn the_worked_example_reads_a_radius_its_own_chart_rates() {
        let inputs = example_crane_inputs();
        let pairs = inputs.chart_pairs();
        let span = (pairs.first().unwrap().0, pairs.last().unwrap().0);
        assert!(inputs.working_radius >= span.0 && inputs.working_radius <= span.1);
        assert!(solve_crane(&inputs, 2000.0).is_ok());
    }

    #[test]
    fn a_radius_outside_the_chart_is_refused_with_the_range_it_rates() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (10.0, 5000.0)],
            working_radius: 22.0,
            chart_source: "excel".to_string(),
            ..CraneInputs::default()
        };
        assert_eq!(
            solve_crane(&inputs, 2000.0).unwrap_err().0,
            "The working radius is outside the load chart, which rates 5.00 m to 10.00 m."
        );
    }

    #[test]
    fn a_jib_angle_outside_the_jib_sheet_is_refused_with_its_own_range() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (10.0, 5000.0)],
            working_radius: 5.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_jibs: vec![JibOption {
                length: 7.2,
                offset: 5.0,
            }],
            jib_config: "boom_jib".to_string(),
            jib_length: Some(7.2),
            jib_offset: Some(5.0),
            chart_jib_points: vec![(45.0, 2500.0), (80.0, 5000.0)],
            boom_angle_deg: Some(20.0),
            ..CraneInputs::default()
        };
        assert_eq!(
            solve_crane(&inputs, 2000.0).unwrap_err().0,
            "The boom angle is outside the jib chart, which rates 45.00 \u{00b0} to 80.00 \u{00b0}."
        );
    }

    #[test]
    fn negative_radius_on_the_chart_is_named() {
        let inputs = CraneInputs {
            chart_points: vec![(10.0, 0.0)],
            working_radius: 5.0,
            chart_source: "excel".to_string(),
            ..CraneInputs::default()
        };
        assert_eq!(
            solve_crane(&inputs, 100.0).unwrap_err().0,
            "Load chart contains a non-positive capacity."
        );
    }

    #[test]
    fn a_new_format_workbook_implies_the_boom_angle_from_the_working_radius() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (20.0, 5000.0)],
            // 34 m boom with the hook 17 m from the x axis, crane on it:
            // cos(angle) = 0.5, so 60 deg.
            working_radius: 17.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![9.0, 15.25, 21.5, 27.75, 34.0],
            chart_boom: Some(34.0),
            chart_position: Some((0.0, 2.8)),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert!((result.boom_angle_deg.unwrap() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn the_radius_is_measured_from_the_x_axis_not_the_crane() {
        // The crane sits 1.7 m left of the axis, so a chart radius of 12 m is
        // a 13.7 m reach: acos(13.7 / 34) = 66.2378 degrees.
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (20.0, 5000.0)],
            working_radius: 12.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((-1.7, 2.8)),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert!((result.boom_angle_deg.unwrap() - 66.23782514659558).abs() < 1e-6);
    }

    #[test]
    fn the_graphs_published_angle_beats_the_implied_one() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (10.0, 5000.0)],
            working_radius: 10.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((-1.7, 2.8)),
            boom_angle_deg: Some(60.0),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 2000.0).unwrap();
        assert!((result.boom_angle_deg.unwrap() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn a_jib_configuration_derives_the_working_radius_from_the_boom_angle() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 10000.0), (30.0, 5000.0)],
            working_radius: 5.0, // not what the jib chart is read at
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((0.0, 2.8)),
            jib_config: "boom_ext_jib".to_string(),
            jib_length: Some(12.8),
            jib_offset: Some(0.0),
            chart_jib_points: vec![(45.0, 400.0), (83.0, 2000.0)],
            boom_angle_deg: Some(60.0),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 1000.0).unwrap();
        // 34 cos 60 + 12.8 cos 60 = 23.4 m from the axis.
        assert!((result.radius_m - 23.4).abs() < 1e-9);
        assert!((result.boom_angle_deg.unwrap() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn a_jib_configuration_is_checked_against_the_jib_table_at_the_boom_angle() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 35000.0), (10.0, 21000.0)],
            working_radius: 10.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((-1.7, 2.8)),
            chart_jibs: vec![JibOption {
                length: 7.2,
                offset: 25.0,
            }],
            jib_config: "boom_jib".to_string(),
            jib_length: Some(7.2),
            jib_offset: Some(25.0),
            // Jib 7.2 m at 25 deg: 1.8 t at 83 deg, 1.65 t at 72 deg.
            chart_jib_points: vec![(83.0, 1800.0), (72.0, 1650.0)],
            boom_angle_deg: Some(72.0),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 1000.0).unwrap();
        // The jib table wins over the main-boom chart at the same radius.
        assert!((result.chart_capacity_kg.unwrap() - 1650.0).abs() < 1e-9);
        assert_eq!(result.capacity_source, "Excel chart");
        assert!((result.boom_angle_deg.unwrap() - 72.0).abs() < 1e-9);
    }

    #[test]
    fn a_jib_angle_between_chart_rows_uses_the_lower_row() {
        // Capacity rises with the boom angle: 1.65 t at 72 deg, 1.8 t at 83.
        // At 80 deg the 83 row's 1.8 t would be optimistic, and interpolating
        // would still claim more than the 72 row. The check uses 72's 1.65 t.
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 35000.0), (10.0, 21000.0)],
            working_radius: 10.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((-1.7, 2.8)),
            jib_config: "boom_jib".to_string(),
            jib_length: Some(7.2),
            jib_offset: Some(25.0),
            chart_jib_points: vec![(83.0, 1800.0), (72.0, 1650.0)],
            boom_angle_deg: Some(80.0),
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 1000.0).unwrap();
        assert!((result.chart_capacity_kg.unwrap() - 1650.0).abs() < 1e-9);
        // The boom really is at 80 deg; only the chart row it is read at is 72.
        assert!((result.boom_angle_deg.unwrap() - 80.0).abs() < 1e-9);
    }

    #[test]
    fn a_jib_angle_below_the_first_row_is_refused() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 35000.0), (10.0, 21000.0)],
            working_radius: 10.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((-1.7, 2.8)),
            jib_config: "boom_jib".to_string(),
            jib_length: Some(7.2),
            jib_offset: Some(25.0),
            chart_jib_points: vec![(83.0, 1800.0), (72.0, 1650.0)],
            boom_angle_deg: Some(60.0),
            ..CraneInputs::default()
        };
        let error = solve_crane(&inputs, 1000.0).unwrap_err();
        assert!(error.0.contains("outside the jib chart"), "{}", error.0);
    }

    #[test]
    fn the_charted_angle_below_never_rounds_up() {
        let points = [(45.0, 500.0), (60.0, 900.0), (65.0, 1800.0)];
        assert_eq!(charted_angle_below(&points, 64.0), Some(60.0));
        assert_eq!(charted_angle_below(&points, 65.0), Some(65.0));
        assert_eq!(charted_angle_below(&points, 90.0), Some(65.0));
        assert_eq!(charted_angle_below(&points, 30.0), None);
    }

    #[test]
    fn a_jib_without_an_angle_publishes_no_capacity_rather_than_the_boom_one() {
        let inputs = CraneInputs {
            chart_points: vec![(5.0, 35000.0), (10.0, 21000.0)],
            working_radius: 0.0,
            chart_source: "excel".to_string(),
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((-1.7, 2.8)),
            jib_config: "boom_jib".to_string(),
            jib_length: Some(7.2),
            jib_offset: Some(25.0),
            chart_jib_points: vec![(83.0, 1800.0), (72.0, 1650.0)],
            ..CraneInputs::default()
        };
        let result = solve_crane(&inputs, 1000.0).unwrap();
        assert_eq!(result.chart_capacity_kg, None);
        assert_eq!(result.capacity_usage_percent, None);
    }

    #[test]
    fn a_jib_angle_is_implied_from_the_radius_for_the_lower_solution() {
        // 34 m boom + 12.8 m jib at 0 deg offset: envelope 46.8 m.
        // Radius 23.4 m (crane on the axis) gives the boom at acos(0.5) = 60.
        let inputs = CraneInputs {
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((0.0, 2.8)),
            jib_config: "boom_ext_jib".to_string(),
            jib_length: Some(12.8),
            jib_offset: Some(0.0),
            ..CraneInputs::default()
        };
        let angle = implied_boom_angle(&inputs, 23.4).unwrap();
        assert!((angle - 60.0).abs() < 1e-6);
    }

    #[test]
    fn a_jib_offset_is_clockwise_and_raises_the_boom_for_the_same_reach() {
        let with_jib = |offset: f64| CraneInputs {
            chart_booms: vec![34.0],
            chart_boom: Some(34.0),
            chart_position: Some((0.0, 2.8)),
            jib_config: "boom_ext_jib".to_string(),
            jib_length: Some(12.8),
            jib_offset: Some(offset),
            ..CraneInputs::default()
        };
        let straight = implied_boom_angle(&with_jib(0.0), 23.4).unwrap();
        let lowered = implied_boom_angle(&with_jib(5.0), 23.4).unwrap();
        // The clockwise offset drops the jib tip, so the boom must rise to
        // keep the same reach: acos(23.4 / 46.7646) + 1.3662 = 61.3419.
        assert!((straight - 60.0).abs() < 1e-9);
        assert!((lowered - 61.34190629216339).abs() < 1e-6);
        assert!(lowered > straight);
    }
}
