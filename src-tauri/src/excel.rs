//! Reading a crane load chart out of a workbook, and the rules that decide what
//! an imported chart does to the form. Ported from `Xlsx.kt`, `ExcelLoader.kt`
//! and `ExcelImport.kt`.
//!
//! Two common load-chart layouts are supported, and the layout is detected
//! rather than chosen: a **column format** (radius / load / boom columns under
//! a header row) and a **matrix format** (boom lengths across the top row,
//! working radius in the first column, capacity in the cells). Capacities in a
//! matrix layout are assumed to be metric tons when the values are small
//! (<= 2000) and kg otherwise, and are converted to kg internally.
//!
//! Two answers here are *decisions* rather than parsing, and both are the
//! desktop's own:
//!
//!  * **Which boom column a matrix chart is read from** — the **longest main
//!    boom**. The jib charts are written for the full boom, so the main boom
//!    stays at its longest length once a workbook is loaded.
//!  * **Which working radius an imported chart settles on** — the farthest
//!    charted radius whose capacity still meets the plan's safety factor.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Read};
use std::path::Path;

use calamine::{open_workbook_from_rs, DataRef, Reader, Xlsx};
use serde::{Deserialize, Serialize};

use crate::calc::{self, CalcException, SafetyRule};
use crate::crane::{ChartRow, CraneInputs, JibOption};
use crate::figures::fmt;

/// A workbook that could not be read, in words an operator can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExcelImportException(pub String);

impl fmt::Display for ExcelImportException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExcelImportException {}

fn err(message: &str) -> ExcelImportException {
    ExcelImportException(message.to_string())
}

/// What `openpyxl` reports when the file is not a workbook at all.
const NOT_A_WORKBOOK: &str =
    "That file is not an Excel workbook. Load charts are read from .xlsx files; a \
     chart from an older .xls or .xlsm file has to be saved as .xlsx first.";

/// A ceiling on the workbook's size.
pub const MAX_CHART_BYTES: usize = 24 * 1024 * 1024;

/// The most rows any one sheet is read for, matching the source's `max_row`.
pub const DEFAULT_MAX_ROWS: usize = 2000;

/// A ceiling on the columns of any sheet, and on the cells held across the whole
/// workbook. A load chart is a small table; a workbook that declares more is not
/// one, and the parser must not be asked to materialise it.
pub const MAX_CHART_COLUMNS: u32 = 256;
pub const MAX_CHART_CELLS: usize = 400_000;

// ---------------------------------------------------------------------------
// The in-memory sheet shape (a Python-shaped cell: text, number, or empty)
// ---------------------------------------------------------------------------

/// One cell, mirroring the `str` / numeric / `None` that `openpyxl` hands the
/// loader.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CellValue {
    Text(String),
    Number(f64),
}

/// One worksheet: its title, and its cells as rows.
#[derive(Debug, Clone, PartialEq)]
pub struct XlsxSheet {
    pub title: String,
    pub rows: Vec<Vec<Option<CellValue>>>,
}

fn map_data_ref(value: &DataRef) -> Option<CellValue> {
    match value {
        DataRef::Int(number) => Some(CellValue::Number(*number as f64)),
        DataRef::Float(number) => Some(CellValue::Number(*number)),
        DataRef::Bool(flag) => Some(CellValue::Number(if *flag { 1.0 } else { 0.0 })),
        DataRef::String(text) => Some(CellValue::Text(text.clone())),
        DataRef::SharedString(text) => Some(CellValue::Text((*text).to_string())),
        _ => None,
    }
}

/// Read every sheet in the workbook, in the workbook's own order.
///
/// Cells are streamed rather than taken as one dense `worksheet_range`: a sheet
/// whose used area spans `A1` to `XFD1048576` would otherwise make the parser
/// allocate the whole rectangle before this crate could apply any limit. The
/// budget is per sheet (rows and columns) and across the workbook (cells), and a
/// workbook over it is refused rather than half-read.
pub fn read_xlsx(bytes: &[u8], max_rows: usize) -> Result<Vec<XlsxSheet>, String> {
    let cursor = Cursor::new(bytes);
    let mut workbook: Xlsx<_> = open_workbook_from_rs::<Xlsx<_>, _>(cursor)
        .map_err(|error| error.to_string())?;

    let names: Vec<String> = workbook
        .sheets_metadata()
        .iter()
        .map(|sheet| sheet.name.clone())
        .collect();

    let mut sheets = Vec::new();
    let mut budget = MAX_CHART_CELLS;
    for name in names {
        let Ok(mut reader) = workbook.worksheet_cells_reader(&name) else {
            continue;
        };
        let mut cells: Vec<(u32, u32, CellValue)> = Vec::new();
        loop {
            match reader.next_cell() {
                Ok(Some(cell)) => {
                    let (row, column) = cell.get_position();
                    // Beyond the row ceiling the sheet is simply cut, as before.
                    if row as usize >= max_rows {
                        break;
                    }
                    if column >= MAX_CHART_COLUMNS || budget == 0 {
                        return Err(err(
                            "That workbook's sheets are larger than a load chart. \
                             Check that it is the chart, not a whole data export.",
                        )
                        .to_string());
                    }
                    budget -= 1;
                    if let Some(value) = map_data_ref(cell.get_value()) {
                        cells.push((row, column, value));
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        if cells.is_empty() {
            continue;
        }
        let first_row = cells.iter().map(|cell| cell.0).min().unwrap_or(0);
        let last_row = cells.iter().map(|cell| cell.0).max().unwrap_or(0);
        let width = cells
            .iter()
            .map(|cell| cell.1 as usize + 1)
            .max()
            .unwrap_or(0);
        let mut rows = vec![vec![None; width]; (last_row - first_row + 1) as usize];
        for (row, column, value) in cells {
            rows[(row - first_row) as usize][column as usize] = Some(value);
        }
        sheets.push(XlsxSheet { title: name, rows });
    }
    Ok(sheets)
}

/// Read a workbook file without ever holding more than the size ceiling, so a
/// large or growing file is refused instead of being read into memory first.
pub fn read_chart_file(path: &Path) -> Result<LoadChartData, ExcelImportException> {
    let too_large = || err("That workbook is larger than 24 MB; check that it is the chart.");
    let metadata = std::fs::metadata(path).map_err(|_| err("That file could not be opened."))?;
    if metadata.len() > MAX_CHART_BYTES as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
    std::fs::File::open(path)
        .map_err(|_| err("That file could not be opened."))?
        .take(MAX_CHART_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| err("That file could not be read."))?;
    if bytes.len() > MAX_CHART_BYTES {
        return Err(too_large());
    }
    read_chart(&bytes)
}

// ---------------------------------------------------------------------------
// The parsed chart
// ---------------------------------------------------------------------------

/// One parsed row. A column-format row carries `load`; a matrix row carries
/// `capacities`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartDataRow {
    pub radius: Option<f64>,
    pub load: Option<f64>,
    pub boom: Option<f64>,
    pub capacities: Vec<Option<f64>>,
}

/// One jib table parsed from the workbook's jib sheet: a jib length at an
/// offset angle, charted against boom angle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JibColumn {
    pub length: f64,
    pub offset: f64,
    /// `(boom angle deg, capacity kg)` points, ascending by angle.
    pub points: Vec<(f64, f64)>,
}

/// A parsed load chart table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadChartData {
    pub rows: Vec<ChartDataRow>,
    pub header_row: usize,
    pub column_map: BTreeMap<String, usize>,
    pub origin: String,
    pub matrix: bool,
    pub booms: Vec<f64>,
    pub unit: String,
    /// The "Crane location on axis (X, Y)" cell the new workbook format
    /// records, when the workbook has one.
    #[serde(default)]
    pub position: Option<(f64, f64)>,
    /// The jib sheet's tables, when the workbook has one.
    #[serde(default)]
    pub jib_columns: Vec<JibColumn>,
    /// The crane a title line above the chart names, e.g. "Tadano TL200M".
    #[serde(default)]
    pub crane_name: Option<String>,
    /// That line's rated capacity, in tonnes.
    #[serde(default)]
    pub crane_capacity_t: Option<f64>,
}

impl LoadChartData {
    /// Rated capacity (kg) at a working radius, from the load column — or, for
    /// a matrix chart, the selected boom-length column.
    pub fn capacity_at(&self, radius: f64, boom_length: Option<f64>) -> Result<f64, CalcException> {
        let pairs: Vec<(f64, f64)> = if self.matrix {
            let index = self.boom_index(boom_length);
            self.rows
                .iter()
                .filter_map(|row| {
                    let radius = row.radius?;
                    let capacity = row.capacities.get(index).copied().flatten()?;
                    Some((radius, capacity))
                })
                .collect()
        } else {
            self.rows
                .iter()
                .filter_map(|row| {
                    let radius = row.radius?;
                    let load = row.load?;
                    Some((radius, load))
                })
                .collect()
        };
        calc::lookup_chart_capacity(&pairs, radius).map_err(CalcException::from)
    }

    /// Which boom column to read, by nearest match. No boom reads the last
    /// workbook entry, the same fallback [`selected_boom_index`] uses; reading
    /// the first column instead would answer from a different boom than the
    /// table and the radius picker are built from.
    pub fn boom_index(&self, boom_length: Option<f64>) -> usize {
        if self.booms.is_empty() {
            return 0;
        }
        let wanted = boom_length.unwrap_or_else(|| *self.booms.last().unwrap());
        let mut best = 0;
        let mut best_diff = f64::MAX;
        for (index, boom) in self.booms.iter().enumerate() {
            let diff = (boom - wanted).abs();
            if diff < best_diff {
                best = index;
                best_diff = diff;
            }
        }
        best
    }
}

// ---------------------------------------------------------------------------
// Parsing (ExcelLoader.kt)
// ---------------------------------------------------------------------------

/// Canonical name -> the column that holds it. Ordered; the first match wins.
const COLUMN_RULES: [(&str, &str); 13] = [
    ("radius", "radius"),
    ("workingradius", "radius"),
    ("r", "radius"),
    ("load", "load"),
    ("ratedload", "load"),
    ("capacit", "load"),
    // Kept verbatim: the value it is compared against has had every
    // non-alphanumeric character removed, so this entry can never match.
    ("safe working load", "load"),
    ("swl", "load"),
    ("boom", "boom"),
    ("boomlength", "boom"),
    ("boompositio", "boom"),
    ("mainsection", "boom"),
    ("length", "boom"),
];

/// A sheet's cells, trimmed and with wholly empty rows dropped — the shape
/// every parser below works on.
pub fn sheet_rows(sheet: &XlsxSheet) -> Vec<Vec<Option<CellValue>>> {
    sheet
        .rows
        .iter()
        .map(|row| -> Vec<Option<CellValue>> {
            row.iter()
                .map(|cell| match cell {
                    Some(CellValue::Text(text)) => {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(CellValue::Text(trimmed.to_string()))
                        }
                    }
                    other => other.clone(),
                })
                .collect()
        })
        .filter(|row| row.iter().any(|cell| cell.is_some()))
        .collect()
}

/// Parse a chart out of the workbook's sheets, in order.
///
/// The first sheet that yields a chart wins. A sheet with nothing on it is
/// skipped rather than ending the search.
pub fn load_chart(
    sheets: &[XlsxSheet],
    column_map: Option<&BTreeMap<String, usize>>,
) -> Result<LoadChartData, CalcException> {
    for sheet in sheets {
        let rows = sheet_rows(sheet);
        if rows.is_empty() {
            continue;
        }

        if let Some(mapping) = column_map {
            if let Some(chart) = parse_column_rows(&rows, 0, mapping, &sheet.title) {
                return Ok(chart);
            }
            continue;
        }

        let (header_index, mapping) = detect_header_row(&rows, 40);
        if mapping.contains_key("radius") && mapping.contains_key("load") {
            if let Some(chart) =
                parse_column_rows(&rows, header_index.unwrap_or(0), &mapping, &sheet.title)
            {
                return Ok(chart);
            }
        }

        let (matrix_row, booms) = detect_matrix(&rows, 12);
        if let Some(matrix_row) = matrix_row {
            if let Some(chart) = parse_matrix_rows(&rows, matrix_row, &booms, &sheet.title) {
                return Ok(chart);
            }
        }
    }
    Err(CalcException(
        "Could not find a load chart in this workbook. Make sure it has \
         either a header row with radius and load columns, or a boom \
         length row across the top with radii in the first column."
            .to_string(),
    ))
}

/// The first number written in a string — `"Jib 7.2 m"` gives 7.2, `"5°"`
/// gives 5. Text without a number gives None.
fn first_number(text: &str) -> Option<f64> {
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() || ch == '.' || (ch == '-' && current.is_empty()) {
            current.push(ch);
        } else if !current.is_empty() {
            if let Ok(value) = current.trim_end_matches('.').parse::<f64>() {
                return Some(value);
            }
            current.clear();
        }
    }
    if current.is_empty() {
        None
    } else {
        current.trim_end_matches('.').parse::<f64>().ok()
    }
}

/// A cell as a number, tolerating a unit suffix or degree sign ("5°").
fn chart_number(value: &Option<CellValue>) -> Option<f64> {
    to_double_or_null(value).or_else(|| match value {
        Some(CellValue::Text(text)) => first_number(text),
        _ => None,
    })
}

/// `"1.7,2.8"` / `"1.7 2.8"` / `"1.7;2.8"` as a pair.
fn pair_from_text(text: &str) -> Option<(f64, f64)> {
    let cleaned = text.replace([';', ' '], ",");
    let mut parts = cleaned.split(',').filter(|part| !part.trim().is_empty());
    let x = parts.next()?.trim().parse::<f64>().ok()?;
    let y = parts.next()?.trim().parse::<f64>().ok()?;
    Some((x, y))
}

/// The "Crane location on axis (X, Y)" value in a sheet, if it has one.
///
/// The value is on the label's right or directly below it, written either as
/// one `x,y` text or as two numeric cells.
pub fn find_position(rows: &[Vec<Option<CellValue>>]) -> Option<(f64, f64)> {
    for (index, row) in rows.iter().enumerate() {
        for (column, cell) in row.iter().enumerate() {
            if !normalise(cell).contains("cranelocation") {
                continue;
            }
            if let Some(right) = row.get(column + 1).and_then(pair_from_cell) {
                return Some(right);
            }
            let Some(below) = rows.get(index + 1) else {
                continue;
            };
            if let Some(below_same) = below.get(column).and_then(pair_from_cell) {
                return Some(below_same);
            }
            if let Some(below_right) = below.get(column + 1).and_then(pair_from_cell) {
                return Some(below_right);
            }
            if let (Some(x), Some(y)) = (
                below.get(column).and_then(chart_number),
                below.get(column + 1).and_then(chart_number),
            ) {
                return Some((x, y));
            }
        }
    }
    None
}

fn pair_from_cell(cell: &Option<CellValue>) -> Option<(f64, f64)> {
    match cell {
        Some(CellValue::Text(text)) => pair_from_text(text),
        _ => None,
    }
}

/// Parse a jib load chart sheet: `Boom angle (°)` down the first column,
/// `Jib 7.2 m`-style headings over one column per offset angle.
///
/// Returns one [`JibColumn`] per (jib length, offset) pair, capacities in kg.
pub fn parse_jib_sheet(rows: &[Vec<Option<CellValue>>]) -> Option<Vec<JibColumn>> {
    let header = (0..rows.len().min(40)).find(|index| {
        let row = &rows[*index];
        let first = row
            .iter()
            .find(|cell| cell.is_some())
            .cloned()
            .unwrap_or(None);
        let norm = normalise(&first);
        // The first cell must *be* the angle heading: the sheet's title text
        // also mentions "boom angle" on many charts.
        norm.starts_with("boomangle")
            || (norm.starts_with("angle")
                && row.iter().any(|cell| normalise(cell).contains("jib")))
    })?;
    let header_row = rows.get(header)?;

    // The group starts: heading cells that name a jib length.
    let mut groups: Vec<(f64, usize)> = Vec::new();
    for (column, cell) in header_row.iter().enumerate() {
        let norm = normalise(cell);
        if norm.contains("jib") {
            if let Some(length) = first_number(&text(cell)).filter(|value| *value > 0.0) {
                groups.push((length, column));
            }
        }
    }
    if groups.is_empty() {
        return None;
    }

    // The offsets row sits under the headings, one column per offset.
    let offsets_row = rows.get(header + 1)?;
    let mut sources: Vec<(f64, f64, usize)> = Vec::new();
    let ends = groups
        .iter()
        .skip(1)
        .map(|(_, column)| *column)
        .chain(std::iter::once(usize::MAX));
    for ((length, start), end) in groups.iter().zip(ends) {
        for column in *start..end.min(offsets_row.len()) {
            if let Some(offset) = chart_number(offsets_row.get(column).unwrap_or(&None)) {
                sources.push((*length, offset, column));
            }
        }
    }
    if sources.is_empty() {
        return None;
    }

    // The data rows: the first cell is the boom angle, the columns are
    // capacities.
    let mut columns: Vec<JibColumn> = sources
        .iter()
        .map(|(length, offset, _)| JibColumn {
            length: *length,
            offset: *offset,
            points: Vec::new(),
        })
        .collect();
    let mut values: Vec<f64> = Vec::new();
    for row in rows.iter().skip(header + 2) {
        let Some(angle) = row.first().and_then(chart_number) else {
            continue;
        };
        for (index, (_, _, column)) in sources.iter().enumerate() {
            let capacity = row
                .get(*column)
                .and_then(chart_number)
                .filter(|value| *value > 0.0);
            if let Some(capacity) = capacity {
                columns[index].points.push((angle, capacity));
                values.push(capacity);
            }
        }
    }
    if values.is_empty() {
        return None;
    }

    let (_, multiplier) = declared_unit(rows).unwrap_or_else(|| detect_unit(&values));
    for column in &mut columns {
        column.points = column
            .points
            .iter()
            .map(|(angle, capacity)| (*angle, capacity * multiplier))
            .collect();
        column
            .points
            .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    }
    // A column with a single point is not a table.
    columns.retain(|column| column.points.len() >= 2);
    if columns.is_empty() {
        return None;
    }
    Some(columns)
}

/// The first row that looks like a header, and the columns it names.
pub fn detect_header_row(
    rows: &[Vec<Option<CellValue>>],
    max_rows: usize,
) -> (Option<usize>, BTreeMap<String, usize>) {
    for (index, row) in rows.iter().enumerate().take(max_rows) {
        let mut mapping: BTreeMap<String, usize> = BTreeMap::new();
        for (column, cell) in row.iter().enumerate() {
            if cell.is_none() || text(cell).trim().is_empty() {
                continue;
            }
            let Some(canonical) = match_header(cell) else {
                continue;
            };
            if !mapping.contains_key(canonical) {
                mapping.insert(canonical.to_string(), column);
            }
        }
        if mapping.len() >= 2 && (mapping.contains_key("radius") || mapping.contains_key("load")) {
            return (Some(index), mapping);
        }
    }
    (None, BTreeMap::new())
}

/// Detect a boom-lengths-across-the-top matrix chart.
pub fn detect_matrix(
    rows: &[Vec<Option<CellValue>>],
    max_rows: usize,
) -> (Option<usize>, Vec<f64>) {
    for index in 0..rows.len().min(max_rows) {
        let row = &rows[index];
        if row.is_empty() {
            continue;
        }
        let Some(first) = row.first() else {
            continue;
        };
        if first.is_none() {
            continue;
        }
        let norm = normalise(first);
        if !(!norm.is_empty() && (norm.contains("radius") || norm == "r")) {
            continue;
        }

        let mut booms: Vec<f64> = Vec::new();
        for cell in row.iter().skip(1) {
            let Some(value) = to_double_or_null(cell) else {
                break;
            };
            if value <= 0.0 {
                break;
            }
            booms.push(value);
        }
        if booms.len() < 2 {
            continue;
        }

        let next = rows.get(index + 1);
        if let Some(next) = next {
            if !next.is_empty() && to_double_or_null(&next[0]).is_some() {
                return (Some(index), booms);
            }
        }
    }
    (None, Vec::new())
}

/// Capacity cells <= 2000 are almost certainly metric tons.
pub fn detect_unit(capacities: &[f64]) -> (String, f64) {
    let largest = capacities.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let largest = if capacities.is_empty() { 0.0 } else { largest };
    if largest <= 2000.0 {
        ("ton".to_string(), 1000.0)
    } else {
        ("kg".to_string(), 1.0)
    }
}

/// The unit the workbook declares in its own words, when it says so.
///
/// A chart's title usually names its unit ("… Unit: ton"). Reading it beats
/// guessing from magnitude, which misreads every small chart written in kg as
/// tonnes — a thousand-fold understatement of usage.
fn declared_unit(rows: &[Vec<Option<CellValue>>]) -> Option<(String, f64)> {
    for row in rows {
        for cell in row {
            let Some(CellValue::Text(text)) = cell else {
                continue;
            };
            let lower = text.to_lowercase();
            let Some(index) = lower.find("unit") else {
                continue;
            };
            let rest = lower[index + 4..]
                .trim_start_matches(|character: char| !character.is_ascii_alphanumeric());
            if rest.starts_with("ton") {
                return Some(("ton".to_string(), 1000.0));
            }
            if rest.starts_with("kg") || rest.starts_with("kilogram") {
                return Some(("kg".to_string(), 1.0));
            }
        }
    }
    None
}

fn parse_column_rows(
    rows: &[Vec<Option<CellValue>>],
    header_row: usize,
    mapping: &BTreeMap<String, usize>,
    title: &str,
) -> Option<LoadChartData> {
    let radius_column = *mapping.get("radius")?;
    let load_column = *mapping.get("load")?;
    let boom_column = mapping.get("boom").copied();

    let mut load_unit = 1.0;
    let norm = normalise(&header_text(rows, header_row, load_column));
    if norm.contains("ton") || norm == "t" || norm == "mt" {
        load_unit = 1000.0;
    } else if norm.starts_with("kg") || norm.starts_with("kilogram") || norm.contains("kg") {
        load_unit = 1.0;
    } else if let Some((_, declared)) = declared_unit(rows) {
        // The header is the closest place a unit belongs; the title is the
        // fallback for a workbook that names it once, at the top.
        load_unit = declared;
    }

    let mut data_rows: Vec<ChartDataRow> = Vec::new();
    for row in rows.iter().skip(header_row + 1) {
        let Some(radius) = row.get(radius_column).and_then(to_double_or_null) else {
            continue;
        };
        let Some(load) = row.get(load_column).and_then(to_double_or_null) else {
            continue;
        };
        let boom = match boom_column {
            Some(column) if column < row.len() => {
                row.get(column).and_then(to_double_or_null)
            }
            _ => None,
        };
        data_rows.push(ChartDataRow {
            radius: Some(radius),
            load: Some(load * load_unit),
            boom,
            capacities: Vec::new(),
        });
    }
    if data_rows.is_empty() {
        return None;
    }
    Some(LoadChartData {
        rows: data_rows,
        header_row,
        column_map: mapping.clone(),
        origin: format!("{title}.xlsx / {title} sheet / header row {}", header_row + 1),
        matrix: false,
        booms: Vec::new(),
        unit: "kg".to_string(),
        position: None,
        jib_columns: Vec::new(),
        crane_name: None,
        crane_capacity_t: None,
    })
}

fn parse_matrix_rows(
    rows: &[Vec<Option<CellValue>>],
    header_row: usize,
    booms: &[f64],
    title: &str,
) -> Option<LoadChartData> {
    let mut data_rows: Vec<ChartDataRow> = Vec::new();
    let mut cell_values: Vec<f64> = Vec::new();

    for row in rows.iter().skip(header_row + 1) {
        let Some(radius) = row.first().and_then(to_double_or_null) else {
            continue;
        };
        let mut capacities: Vec<Option<f64>> = Vec::new();
        for (index, _) in booms.iter().enumerate() {
            let column = index + 1;
            let value = if column < row.len() {
                to_double_or_null(&row[column])
            } else {
                None
            };
            capacities.push(value);
            if let Some(value) = value {
                cell_values.push(value);
            }
        }
        data_rows.push(ChartDataRow {
            radius: Some(radius),
            load: None,
            boom: None,
            capacities,
        });
    }
    if data_rows.is_empty() {
        return None;
    }

    let (unit, multiplier) = declared_unit(rows).unwrap_or_else(|| detect_unit(&cell_values));
    let scaled: Vec<ChartDataRow> = data_rows
        .into_iter()
        .map(|row| ChartDataRow {
            capacities: row
                .capacities
                .into_iter()
                .map(|value| value.map(|value| value * multiplier))
                .collect(),
            ..row
        })
        .collect();
    Some(LoadChartData {
        rows: scaled,
        header_row,
        column_map: BTreeMap::new(),
        origin: format!(
            "{title}.xlsx / {title} sheet / boom length row {} / unit {unit}",
            header_row + 1
        ),
        matrix: true,
        booms: booms.to_vec(),
        unit,
        position: None,
        jib_columns: Vec::new(),
        crane_name: None,
        crane_capacity_t: None,
    })
}

/// A crane title line, e.g. `Tadano TL200M (20 ton)`.
///
/// The workbook names the machine above its chart table and gives its rating in
/// brackets. Only a line that carries a rating is read, so a heading such as
/// "TOTAL RATED LOADS — With outriggers fully extended (360°)" cannot be
/// mistaken for one.
fn crane_line(text: &str) -> Option<(String, f64)> {
    let open = text.rfind('(')?;
    let close = text.rfind(')')?;
    if close < open {
        return None;
    }
    let inner = text[open + 1..close].trim();
    let digits: String = inner
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect();
    let value: f64 = digits.parse().ok()?;
    let unit = inner[digits.len()..].trim().to_lowercase();
    let tonnes = match unit.as_str() {
        "t" | "ton" | "tons" | "tonne" | "tonnes" => value,
        "kg" => value / 1000.0,
        _ => return None,
    };
    let name = text[..open]
        .trim()
        .trim_end_matches(['-', ':', ',', '|'])
        .trim()
        .to_string();
    if name.is_empty() || tonnes <= 0.0 {
        return None;
    }
    Some((name, tonnes))
}

/// The first crane title line in a sheet's rows, and its rating.
fn find_crane_line(rows: &[Vec<Option<CellValue>>]) -> Option<(String, f64)> {
    for row in rows.iter().take(15) {
        for cell in row {
            if let Some(CellValue::Text(text)) = cell {
                if let Some(found) = crane_line(text) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn header_text(rows: &[Vec<Option<CellValue>>], header_row: usize, column: usize) -> Option<CellValue> {
    rows.get(header_row).and_then(|row| row.get(column)).cloned().flatten()
}

/// Lowercase, then every non-alphanumeric character removed.
pub fn normalise(value: &Option<CellValue>) -> String {
    text(value)
        .trim()
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Whether a heading names one of the canonical columns, and which.
pub fn match_header(value: &Option<CellValue>) -> Option<&'static str> {
    let norm = normalise(value);
    if norm.is_empty() {
        return None;
    }
    for (matcher, canonical) in COLUMN_RULES {
        if norm.contains(matcher) || matcher.contains(&norm) {
            return Some(canonical);
        }
    }
    None
}

/// A cell as a number, or None.
///
/// A comma-grouped figure is un-grouped first, because a chart pasted out of a
/// formatted report carries `1,250` rather than `1250`.
pub fn to_double_or_null(value: &Option<CellValue>) -> Option<f64> {
    match value {
        None => None,
        Some(CellValue::Number(number)) => Some(*number),
        Some(CellValue::Text(text)) => {
            let cleaned = text.trim().replace(',', "");
            if cleaned.is_empty() {
                None
            } else {
                cleaned.parse::<f64>().ok()
            }
        }
    }
}

/// A cell as text, the way Python's `str()` would render it.
fn text(value: &Option<CellValue>) -> String {
    match value {
        None => String::new(),
        Some(CellValue::Text(text)) => text.clone(),
        Some(CellValue::Number(number)) => {
            // A whole number is rendered without a decimal point so a heading
            // like "9" normalises the same way.
            if number.is_finite() && *number == number.floor() {
                format!("{}", *number as i64)
            } else {
                format!("{number}")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// What a chart does to the form (ExcelImport.kt)
// ---------------------------------------------------------------------------

/// Parse a workbook already in memory.
pub fn read_chart(bytes: &[u8]) -> Result<LoadChartData, ExcelImportException> {
    if bytes.is_empty() {
        return Err(err("That file was empty."));
    }
    if bytes.len() > MAX_CHART_BYTES {
        return Err(err(&format!(
            "That file is {} MB, too large to be a load chart. Load charts are small tables.",
            bytes.len() / 1048576
        )));
    }
    if !bytes.starts_with(b"PK") {
        return Err(err(NOT_A_WORKBOOK));
    }
    let sheets = match read_xlsx(bytes, DEFAULT_MAX_ROWS) {
        Ok(sheets) => sheets,
        Err(message) => {
            if message.to_lowercase().contains("zip") || message.to_lowercase().contains("central directory") {
                return Err(err(NOT_A_WORKBOOK));
            }
            return Err(err(&format!("That workbook could not be read: {message}")));
        }
    };
    let mut chart = load_chart(&sheets, None).map_err(|exc| ExcelImportException(exc.0))?;
    // The new workbook format adds a crane position and a second, jib sheet.
    // Both are extras: a workbook without them parses exactly as it always did.
    let parsed: Vec<Vec<Vec<Option<CellValue>>>> = sheets.iter().map(sheet_rows).collect();
    if chart.position.is_none() {
        chart.position = parsed.iter().find_map(|rows| find_position(rows));
    }
    chart.jib_columns = parsed
        .iter()
        .find_map(|rows| parse_jib_sheet(rows))
        .unwrap_or_default();
    if let Some((name, capacity_t)) = parsed.iter().find_map(|rows| find_crane_line(rows)) {
        chart.crane_name = Some(name);
        chart.crane_capacity_t = Some(capacity_t);
    }
    Ok(chart)
}

/// The boom lengths the operator may switch between, in workbook order.
pub fn available_booms(chart: &LoadChartData) -> Vec<f64> {
    if !chart.matrix || chart.booms.is_empty() {
        return Vec::new();
    }
    chart.booms.clone()
}

/// Which boom column the chart is read from.
///
/// Given none, the last workbook entry — only a fallback: imports pass the
/// longest main boom explicitly.
pub fn selected_boom_index(chart: &LoadChartData, boom: Option<f64>) -> usize {
    if !chart.matrix || chart.booms.is_empty() {
        return 0;
    }
    let wanted = boom.unwrap_or_else(|| *chart.booms.last().unwrap());
    chart.boom_index(Some(wanted))
}

/// The boom length the chart is read from, or None for a column-format chart.
pub fn selected_boom_length(chart: &LoadChartData, boom: Option<f64>) -> Option<f64> {
    if !chart.matrix || chart.booms.is_empty() {
        return None;
    }
    chart.booms.get(selected_boom_index(chart, boom)).copied()
}

/// The radii the operator may pick at this boom, ascending and deduplicated.
pub fn chart_radii(chart: &LoadChartData, boom: Option<f64>) -> Vec<f64> {
    let mut found: Vec<f64> = Vec::new();
    if chart.matrix {
        let index = selected_boom_index(chart, boom);
        for row in &chart.rows {
            if let Some(radius) = row.radius {
                if row.capacities.get(index).copied().flatten().is_some() {
                    found.push(radius);
                }
            }
        }
    } else {
        for row in &chart.rows {
            if let Some(radius) = row.radius {
                if row.load.is_some() {
                    found.push(radius);
                }
            }
        }
    }
    found.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    found.dedup();
    found
}

/// The charted points at `boom`, as `(radius, capacity, boom or None)`.
pub fn usable_rows(
    chart: &LoadChartData,
    boom: Option<f64>,
) -> Vec<(f64, f64, Option<f64>)> {
    let index = selected_boom_index(chart, boom);
    let boom_out = selected_boom_length(chart, boom);
    let mut out = Vec::new();
    if chart.matrix {
        for row in &chart.rows {
            let Some(radius) = row.radius else {
                continue;
            };
            let Some(capacity) = row.capacities.get(index).copied().flatten() else {
                continue;
            };
            out.push((radius, capacity, boom_out));
        }
    } else {
        for row in &chart.rows {
            let Some(radius) = row.radius else {
                continue;
            };
            let Some(load) = row.load else {
                continue;
            };
            out.push((radius, load, row.boom));
        }
    }
    out
}

/// The chart at `boom` as `(radius, capacity)` pairs, in workbook order.
pub fn chart_points(
    chart: &LoadChartData,
    boom: Option<f64>,
) -> Result<Vec<(f64, f64)>, ExcelImportException> {
    let points: Vec<(f64, f64)> = usable_rows(chart, boom)
        .into_iter()
        .filter(|(radius, capacity, _)| *radius > 0.0 && *capacity > 0.0)
        .map(|(radius, capacity, _)| (radius, capacity))
        .collect();
    if points.is_empty() {
        return Err(err(
            "No charted capacities were found in that workbook. It has the \
             shape of a load chart but every row is empty.",
        ));
    }
    Ok(points)
}

/// The working radius the desktop would settle on for this lift, or None.
///
/// The lift needs the `safety` rule's required capacity, and the radius picked
/// is the **farthest** one whose capacity still meets it.
pub fn suggest_radius(
    chart: &LoadChartData,
    gross: f64,
    boom: Option<f64>,
    safety: SafetyRule,
) -> Option<f64> {
    if gross <= 0.0 {
        return None;
    }
    let required = safety.required(gross).ok()?;
    let items: Vec<(Option<f64>, Option<f64>)> = if chart.matrix {
        let index = selected_boom_index(chart, boom);
        chart
            .rows
            .iter()
            .map(|row| (row.radius, row.capacities.get(index).copied().flatten()))
            .collect()
    } else {
        chart.rows.iter().map(|row| (row.radius, row.load)).collect()
    };
    let mut feasible: Vec<f64> = items
        .into_iter()
        .filter_map(|(radius, capacity)| {
            let radius = radius?;
            let capacity = capacity?;
            if capacity >= required {
                Some(radius)
            } else {
                None
            }
        })
        .collect();
    feasible.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    feasible.last().copied()
}

/// The charted capacity at `radius`, or None where the desktop has none.
pub fn capacity_at(chart: &LoadChartData, radius: f64, boom: Option<f64>) -> Option<f64> {
    if radius <= 0.0 {
        return None;
    }
    let points = chart_points(chart, boom).ok()?;
    calc::lookup_chart_capacity(&points, radius).ok()
}

/// The boom of the workbook row nearest `radius`, or None.
pub fn nearest_row_boom(chart: &LoadChartData, radius: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    let mut best_diff = f64::MAX;
    for row in &chart.rows {
        let Some(boom) = row.boom else {
            continue;
        };
        let Some(row_radius) = row.radius else {
            continue;
        };
        let diff = (row_radius - radius).abs();
        if diff < best_diff {
            best = Some(boom);
            best_diff = diff;
        }
    }
    best
}

/// What a workbook writes down into the one manual entry, or None.
///
/// The desktop's *"mirror the current Excel selection (radius, rated load,
/// boom length) into the manual entry so both load-chart views stay in sync"* —
/// three fields, and **not the boom angle**.
pub fn mirrored_point(
    chart: &LoadChartData,
    radius: f64,
    boom: Option<f64>,
) -> Option<(f64, f64, Option<f64>)> {
    if radius <= 0.0 {
        return None;
    }
    let column = if chart.matrix { boom } else { None };
    let capacity = capacity_at(chart, radius, column)?;
    if capacity <= 0.0 {
        return None;
    }
    let out_boom = if chart.matrix {
        boom
    } else {
        nearest_row_boom(chart, radius)
    };
    Some((radius, capacity, out_boom))
}

/// Which boom column a matrix chart is read from, or empty for a column chart.
///
/// **Recomputed on every boom change**: a label still reading "31 m" over a
/// 27.5 m chart is worse than no label.
pub fn matrix_note(chart: &LoadChartData, boom: Option<f64>) -> String {
    match selected_boom_length(chart, boom) {
        Some(selected) => format!(" \u{2014} read from boom {} m", trimmed(selected)),
        None => String::new(),
    }
}

/// The line shown under the chart, in the desktop's own words.
pub fn chart_label(chart: &LoadChartData, name: &str, boom: Option<f64>) -> String {
    let unit = if chart.unit.is_empty() {
        "kg".to_string()
    } else {
        chart.unit.clone()
    };
    format!(
        "{name} (capacity in {unit}){}",
        matrix_note(chart, boom)
    )
}

/// A whole number without its trailing zeros, the way Python's `%g` renders it.
fn trimmed(value: f64) -> String {
    let formatted = format!("{value}");
    if formatted.contains('.') {
        formatted.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        formatted
    }
}

/// The inputs after importing `chart`.
pub fn imported_inputs(
    inputs: &CraneInputs,
    chart: &LoadChartData,
    name: &str,
    gross: f64,
    safety: SafetyRule,
) -> CraneInputs {
    let booms = available_booms(chart);
    // The workbook's longest main boom, per the operator's rule: the jib
    // charts are written for the full boom, so the main boom stays at its
    // longest length.
    let boom = booms
        .iter()
        .copied()
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let imported = applied(inputs, chart, name, boom, gross, safety);
    // The workbook's own title line names the crane and its rating; a workbook
    // that carries neither leaves what the operator typed alone.
    CraneInputs {
        name: chart.crane_name.clone().unwrap_or(imported.name),
        capacity_t: chart.crane_capacity_t.unwrap_or(imported.capacity_t),
        ..imported
    }
}

/// The inputs after the operator picks a different boom.
pub fn boom_changed(
    inputs: &CraneInputs,
    chart: &LoadChartData,
    boom: f64,
    gross: f64,
    safety: SafetyRule,
) -> CraneInputs {
    applied(inputs, chart, &inputs.chart_name, Some(boom), gross, safety)
}

fn applied(
    inputs: &CraneInputs,
    chart: &LoadChartData,
    name: &str,
    boom: Option<f64>,
    gross: f64,
    safety: SafetyRule,
) -> CraneInputs {
    let suggested = suggest_radius(chart, gross, boom, safety);
    // A declined suggestion leaves the radius where it was. On a fresh import
    // with nothing that carries the lift there is no radius to keep, so the
    // chart's shortest one is used: the check then reports the overload at the
    // chart's best figure instead of leaving the tab blank.
    let radius = suggested
        .or(Some(inputs.working_radius).filter(|radius| *radius > 0.0))
        .or_else(|| chart_radii(chart, boom).first().copied())
        .unwrap_or(0.0);
    let points = chart_points(chart, boom).unwrap_or_default();
    let mirrored = mirrored_point(chart, radius, boom);
    // A boom with no charted rows has nothing to mirror. Keeping the previous
    // boom's row would publish its capacity under the new boom's own label.
    let rows = if points.is_empty() {
        vec![ChartRow::default()]
    } else {
        mirror_into(&inputs.rows, mirrored)
    };

    CraneInputs {
        rows,
        chart_points: points,
        chart_source: "excel".to_string(),
        chart_name: name.to_string(),
        chart_label: chart_label(chart, name, boom),
        chart_booms: available_booms(chart),
        chart_boom: boom,
        chart_radii: chart_radii(chart, boom),
        working_radius: radius,
        chart_position: chart.position,
        chart_jibs: jib_options(chart),
        jib_config: "boom".to_string(),
        jib_length: None,
        jib_offset: None,
        chart_jib_points: Vec::new(),
        boom_angle_deg: None,
        ..inputs.clone()
    }
}

/// The inputs after the operator picks a different working radius.
///
/// **The mirror follows, and that is the whole point of it.** The suggested
/// radius is deliberately **not** re-asked here. The graph's published boom
/// angle is cleared: it belonged to the old radius, and the geometry derives
/// the new one.
pub fn radius_changed(inputs: &CraneInputs, chart: &LoadChartData, radius: f64) -> CraneInputs {
    let mirrored = mirrored_point(chart, radius, inputs.chart_boom);
    CraneInputs {
        working_radius: radius,
        rows: mirror_into(&inputs.rows, mirrored),
        boom_angle_deg: None,
        ..inputs.clone()
    }
}

/// Write a mirrored point into the one manual entry.
fn mirror_into(
    rows: &[ChartRow],
    mirrored: Option<(f64, f64, Option<f64>)>,
) -> Vec<ChartRow> {
    let Some((radius, capacity, boom)) = mirrored else {
        return rows.to_vec();
    };
    let entry = rows.first().copied().unwrap_or_default();
    vec![ChartRow {
        radius,
        capacity,
        boom: boom.unwrap_or(entry.boom),
        ..entry
    }]
}

/// The inputs after the operator types in the manual entry.
///
/// **This drops the workbook entirely — boom and all.** — the narrowing the
/// Android build states deliberately. The working radius then follows the
/// edited row through [`crate::crane::manual_radius`].
pub fn forget_chart(inputs: &CraneInputs) -> CraneInputs {
    CraneInputs {
        rows: vec![inputs.rows.first().copied().unwrap_or_default()],
        chart_points: Vec::new(),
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
        ..inputs.clone()
    }
}

/// The inputs after the operator edits the one manual entry row.
///
/// The workbook is dropped, the row becomes the only row, and the working
/// radius follows the row when the rule says it should (a single complete row
/// always moves it; several complete rows only fill an unset radius).
pub fn manual_edit(inputs: &CraneInputs, row: ChartRow) -> CraneInputs {
    let forgotten = forget_chart(inputs);
    let rows = vec![row];
    let radius = crate::crane::manual_radius(&rows, inputs.working_radius)
        .unwrap_or(inputs.working_radius);
    CraneInputs {
        rows,
        working_radius: radius,
        ..forgotten
    }
}

/// The jib tables a workbook offers, as (length, offset) pairs in order.
pub fn jib_options(chart: &LoadChartData) -> Vec<JibOption> {
    let mut options: Vec<JibOption> = Vec::new();
    for column in &chart.jib_columns {
        let option = JibOption {
            length: column.length,
            offset: column.offset,
        };
        if !options.contains(&option) {
            options.push(option);
        }
    }
    options
}

/// The selected jib column's `(boom angle, capacity kg)` points, or empty.
pub fn jib_points(
    chart: &LoadChartData,
    length: Option<f64>,
    offset: Option<f64>,
) -> Vec<(f64, f64)> {
    let (Some(length), Some(offset)) = (length, offset) else {
        return Vec::new();
    };
    chart
        .jib_columns
        .iter()
        .find(|column| {
            (column.length - length).abs() < 1e-9 && (column.offset - offset).abs() < 1e-9
        })
        .map(|column| column.points.clone())
        .unwrap_or_default()
}

/// The boom angle an operator would settle on for this lift, or None.
///
/// The jib counterpart of [`suggest_radius`]: the lift needs the `safety`
/// rule's required capacity, and the angle picked is the **farthest reach**
/// whose capacity still meets it — the smallest charted angle.
pub fn suggest_jib_angle(
    points: &[(f64, f64)],
    gross: f64,
    safety: SafetyRule,
) -> Option<f64> {
    if gross <= 0.0 {
        return None;
    }
    let required = safety.required(gross).ok()?;
    let mut feasible: Vec<f64> = points
        .iter()
        .filter(|(_, capacity)| *capacity >= required)
        .map(|(angle, _)| *angle)
        .collect();
    feasible.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    feasible.first().copied()
}

/// The inputs after the operator changes the jib configuration or selection.
///
/// With a jib the boom angle is re-suggested for the new table — the farthest
/// reach that still meets the plan's safety factor — the same way the working
/// radius is suggested for the main boom. With no lift to check against it stays unset
/// and the graph's geometry supplies it. Switching **back** to the main boom
/// restores that radius basis through [`applied`]: the jib's reach and angle
/// belonged to the jib's table and are cleared with it.
pub fn jib_changed(
    inputs: &CraneInputs,
    chart: &LoadChartData,
    config: &str,
    length: Option<f64>,
    offset: Option<f64>,
    gross: f64,
    safety: SafetyRule,
) -> CraneInputs {
    let config = match config {
        "boom_jib" | "boom_ext_jib" => config.to_string(),
        _ => "boom".to_string(),
    };
    // Back on the main boom there is no jib table to read: the tab returns to
    // the basis the import sets up, radius and all. Choosing a boom angle is
    // the jib's input, not the main boom's, so leaving the jib's radius in
    // place would check the main boom at a reach no chart row supports.
    if config == "boom" {
        return applied(inputs, chart, &inputs.chart_name, inputs.chart_boom, gross, safety);
    }
    let points = jib_points(chart, length, offset);
    let suggested = suggest_jib_angle(&points, gross, safety);
    let mut rows = inputs.rows.clone();
    if let Some(row) = rows.first_mut() {
        row.angle = suggested.unwrap_or(0.0);
    }
    CraneInputs {
        rows,
        jib_config: config,
        jib_length: length,
        jib_offset: offset,
        chart_jib_points: points,
        boom_angle_deg: suggested,
        ..inputs.clone()
    }
}

/// The inputs after the safety rule changed, with the suggestion re-run.
///
/// The radius (or, on a jib, the boom angle) is an input: the operator can
/// move it, and a rule change must not quietly walk the crane somewhere else.
/// So the suggestion is re-run only while the current value is still the
/// previous rule's suggestion. Once the operator picks their own radius, a
/// rule change re-bands the check and leaves the crane where they put it.
pub fn resuggested(
    inputs: &CraneInputs,
    chart: &LoadChartData,
    gross: f64,
    previous: SafetyRule,
    next: SafetyRule,
) -> CraneInputs {
    if inputs.chart_source != "excel" {
        return inputs.clone();
    }
    if inputs.jib_active() {
        let points = jib_points(chart, inputs.jib_length, inputs.jib_offset);
        let old = suggest_jib_angle(&points, gross, previous);
        let new = suggest_jib_angle(&points, gross, next);
        let untouched = is_suggestion(inputs.boom_angle_deg, old);
        if untouched {
            if let (Some(old), Some(new)) = (old, new) {
                if (old - new).abs() >= 1e-9 {
                    return jib_changed(
                        inputs,
                        chart,
                        &inputs.jib_config,
                        inputs.jib_length,
                        inputs.jib_offset,
                        gross,
                        next,
                    );
                }
            }
        }
        return inputs.clone();
    }
    let old = suggest_radius(chart, gross, inputs.chart_boom, previous);
    let new = suggest_radius(chart, gross, inputs.chart_boom, next);
    let untouched = is_suggestion(Some(inputs.working_radius), old);
    match (old, new) {
        (Some(old), Some(new)) if untouched && (old - new).abs() >= 1e-9 => {
            radius_changed(inputs, chart, new)
        }
        _ => inputs.clone(),
    }
}

/// Whether the current value is still the suggestion the old rule made.
fn is_suggestion(current: Option<f64>, suggested: Option<f64>) -> bool {
    matches!(
        (current, suggested),
        (Some(current), Some(suggested)) if (current - suggested).abs() < 1e-9
    )
}

/// The workbook table the Crane tab shows under the chart controls.
///
/// `(headers, rows)` of already-formatted strings; the matrix layout lists the
/// column read at `boom` (which is column 0 when no boom is named — the same
/// reading `capacity_at` takes), the column layout lists its own three columns.
pub fn chart_table(chart: &LoadChartData, boom: Option<f64>) -> (Vec<String>, Vec<Vec<String>>) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    if chart.matrix {
        // Only the radii this boom column actually charts: reading the other
        // rows would clamp the last capacity down the rest of the table.
        for (radius, capacity, _) in usable_rows(chart, boom) {
            if radius > 0.0 && capacity > 0.0 {
                rows.push(vec![
                    fmt(Some(radius), 2, "m"),
                    fmt(Some(capacity), 2, "kg"),
                ]);
            }
        }
        (vec!["Radius".to_string(), "Capacity".to_string()], rows)
    } else {
        for row in &chart.rows {
            let Some(radius) = row.radius else {
                continue;
            };
            let Some(load) = row.load else {
                continue;
            };
            if radius > 0.0 && load > 0.0 {
                rows.push(vec![
                    fmt(Some(radius), 2, "m"),
                    fmt(Some(load), 2, "kg"),
                    fmt(row.boom, 2, "m"),
                ]);
            }
        }
        (
            vec![
                "Radius".to_string(),
                "Load".to_string(),
                "Boom".to_string(),
            ],
            rows,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    #[derive(Clone, Copy)]
    enum FixtureCell {
        S(&'static str),
        N(f64),
    }

    use FixtureCell::{N, S};

    fn column_letters(mut index: usize) -> String {
        let mut out = String::new();
        loop {
            out.insert(0, (b'A' + (index % 26) as u8) as char);
            if index < 26 {
                break;
            }
            index = index / 26 - 1;
        }
        out
    }

    fn build_workbook(sheet_name: &str, rows: &[Vec<FixtureCell>]) -> Vec<u8> {
        let mut shared: Vec<String> = Vec::new();
        let mut sheet_rows = String::new();
        for (row_index, row) in rows.iter().enumerate() {
            sheet_rows.push_str(&format!("<row r=\"{}\">", row_index + 1));
            for (column, cell) in row.iter().enumerate() {
                let reference = format!("{}{}", column_letters(column), row_index + 1);
                match cell {
                    S(value) => {
                        let index = shared.iter().position(|item| item == value).unwrap_or_else(|| {
                            shared.push(value.to_string());
                            shared.len() - 1
                        });
                        sheet_rows.push_str(&format!(
                            "<c r=\"{reference}\" t=\"s\"><v>{index}</v></c>"
                        ));
                    }
                    N(value) => {
                        sheet_rows.push_str(&format!(
                            "<c r=\"{reference}\"><v>{value}</v></c>"
                        ));
                    }
                }
            }
            sheet_rows.push_str("</row>");
        }
        let shared_items: String = shared
            .iter()
            .map(|item| format!("<si><t>{item}</t></si>"))
            .collect();

        let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
<Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>\
</Types>";
        let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
</Relationships>";
        let workbook = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
<sheets><sheet name=\"{sheet_name}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        );
        let workbook_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
</Relationships>";
        let sheet = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<sheetData>{sheet_rows}</sheetData></worksheet>"
        );
        let shared_strings = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" count=\"{}\" uniqueCount=\"{}\">\
{shared_items}</sst>",
            shared.len(),
            shared.len()
        );

        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        let mut put = |name: &str, content: &str| {
            writer.start_file(name, options).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        };
        put("[Content_Types].xml", content_types);
        put("_rels/.rels", rels);
        put("xl/workbook.xml", &workbook);
        put("xl/_rels/workbook.xml.rels", workbook_rels);
        put("xl/worksheets/sheet1.xml", &sheet);
        put("xl/sharedStrings.xml", &shared_strings);
        writer.finish().unwrap().into_inner()
    }

    fn matrix_rows() -> Vec<Vec<FixtureCell>> {
        vec![
            vec![S("Radius"), N(9.8), N(13.3), N(16.9), N(20.4), N(23.9), N(27.5), N(31.0)],
            vec![N(3.0), N(20.0), N(17.5), N(14.5), N(12.0), N(10.0), N(8.5), N(7.0)],
            vec![N(5.0), N(18.0), N(15.0), N(12.5), N(10.5), N(8.5), N(7.0), N(5.5)],
            vec![N(10.0), N(12.0), N(10.0), N(8.0), N(6.5), N(5.0), N(3.5), N(2.5)],
            vec![N(16.0), N(8.0), N(6.5), N(5.0), N(4.0), N(3.0), N(2.0), N(1.5)],
        ]
    }

    /// A matrix whose longest boom column is entirely blank.
    fn sparse_matrix_rows() -> Vec<Vec<FixtureCell>> {
        vec![
            vec![S("Radius"), N(9.8), N(13.3)],
            vec![N(3.0), N(20.0)],
            vec![N(5.0), N(18.0)],
            vec![N(10.0), N(12.0)],
        ]
    }

    fn column_rows() -> Vec<Vec<FixtureCell>> {
        vec![
            vec![S("Radius"), S("Load"), S("Boom Length")],
            vec![N(5.0), N(10000.0), N(20.0)],
            vec![N(10.0), N(5000.0), N(20.0)],
            vec![N(15.0), N(2500.0), N(20.0)],
        ]
    }

    fn descending_rows() -> Vec<Vec<FixtureCell>> {
        vec![
            vec![S("Radius"), N(31.0), N(27.5), N(9.8)],
            vec![N(10.0), N(2500.0), N(3500.0), N(12000.0)],
            vec![N(16.0), N(1500.0), N(2000.0), N(8000.0)],
        ]
    }

    fn matrix_chart() -> LoadChartData {
        read_chart(&build_workbook("Chart", &matrix_rows())).unwrap()
    }

    fn column_chart() -> LoadChartData {
        read_chart(&build_workbook("Chart", &column_rows())).unwrap()
    }

    #[test]
    fn a_crane_title_line_names_the_machine_and_its_rating() {
        assert_eq!(
            crane_line("Tadano TL200M (20 ton)"),
            Some(("Tadano TL200M".to_string(), 20.0))
        );
        assert_eq!(
            crane_line("Tadano TR350M-1 (30 TON)"),
            Some(("Tadano TR350M-1".to_string(), 30.0))
        );
        assert_eq!(
            crane_line("Kobelco CKE90G-2 (20000 kg)"),
            Some(("Kobelco CKE90G-2".to_string(), 20.0))
        );
        // A heading that names no rating is not a crane line.
        assert_eq!(
            crane_line("TOTAL RATED LOADS \u{2014} With outriggers fully extended (360\u{00b0}), Unit: ton"),
            None
        );
        assert_eq!(crane_line("Crane location on axis (X, Y)"), None);
        assert_eq!(crane_line(""), None);
    }

    #[test]
    fn a_workbook_title_line_fills_the_crane_name_and_rating() {
        let mut rows = vec![vec![S("Tadano TL200M (20 ton)")]];
        rows.extend(matrix_rows());
        let chart = read_chart(&build_workbook("Chart", &rows)).unwrap();
        assert_eq!(chart.crane_name.as_deref(), Some("Tadano TL200M"));
        assert_eq!(chart.crane_capacity_t, Some(20.0));

        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        assert_eq!(imported.name, "Tadano TL200M");
        assert!((imported.capacity_t - 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_workbook_without_a_title_line_leaves_the_crane_fields_alone() {
        let chart = matrix_chart();
        assert_eq!(chart.crane_name, None);
        let typed = CraneInputs {
            name: "Typed on the tab".to_string(),
            capacity_t: 40.0,
            ..CraneInputs::default()
        };
        let imported = imported_inputs(&typed, &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        assert_eq!(imported.name, "Typed on the tab");
        assert!((imported.capacity_t - 40.0).abs() < 1e-9);
    }

    #[test]
    fn a_matrix_workbook_parses_to_the_references_own_table() {
        let chart = matrix_chart();
        assert!(chart.matrix);
        assert_eq!(
            chart.booms,
            vec![9.8, 13.3, 16.9, 20.4, 23.9, 27.5, 31.0]
        );
        assert_eq!(chart.unit, "ton");
        assert_eq!(chart.origin, "Chart.xlsx / Chart sheet / boom length row 1 / unit ton");
        assert_eq!(chart.rows.len(), 4);
        assert!((chart.rows[0].radius.unwrap() - 3.0).abs() < 1e-9);
        let capacities: Vec<f64> = chart.rows[0]
            .capacities
            .iter()
            .map(|value| value.unwrap())
            .collect();
        assert_eq!(
            capacities,
            vec![
                20000.0, 17500.0, 14500.0, 12000.0, 10000.0, 8500.0, 7000.0
            ]
        );
        assert!((chart.rows[3].radius.unwrap() - 16.0).abs() < 1e-9);
        let last: Vec<f64> = chart.rows[3]
            .capacities
            .iter()
            .map(|value| value.unwrap())
            .collect();
        assert_eq!(
            last,
            vec![8000.0, 6500.0, 5000.0, 4000.0, 3000.0, 2000.0, 1500.0]
        );
    }

    #[test]
    fn a_matrix_workbook_is_looked_up_at_the_named_boom() {
        let chart = matrix_chart();
        assert!((chart.capacity_at(10.0, Some(27.5)).unwrap() - 3500.0).abs() < 1e-9);
        assert!((chart.capacity_at(10.0, Some(31.0)).unwrap() - 2500.0).abs() < 1e-9);
    }

    #[test]
    fn a_declared_kg_chart_is_not_read_as_tonnes() {
        let rows = vec![
            vec![S("TOTAL RATED LOADS \u{2014} Unit: kg")],
            vec![S("Radius"), N(9.8), N(13.3)],
            vec![N(3.0), N(2000.0), N(1500.0)],
            vec![N(5.0), N(1200.0), N(900.0)],
        ];
        let chart = read_chart(&build_workbook("Chart", &rows)).unwrap();
        assert_eq!(chart.unit, "kg");
        assert!((chart.capacity_at(3.0, Some(9.8)).unwrap() - 2000.0).abs() < 1e-9);
    }

    #[test]
    fn a_declared_ton_chart_keeps_tonnes_even_when_the_figures_are_large() {
        let rows = vec![
            vec![S("TOTAL RATED LOADS \u{2014} Unit: ton")],
            vec![S("Radius"), N(9.8), N(13.3)],
            vec![N(3.0), N(2500.0), N(2200.0)],
        ];
        let chart = read_chart(&build_workbook("Chart", &rows)).unwrap();
        assert_eq!(chart.unit, "ton");
        assert!((chart.capacity_at(3.0, Some(9.8)).unwrap() - 2_500_000.0).abs() < 1e-9);
    }

    #[test]
    fn a_column_chart_takes_the_unit_from_its_title_when_the_header_is_silent() {
        let rows = vec![
            vec![S("TOTAL RATED LOADS \u{2014} Unit: ton")],
            vec![S("Radius"), S("Load"), S("Boom")],
            vec![N(5.0), N(20.0), N(20.0)],
        ];
        let chart = read_chart(&build_workbook("Chart", &rows)).unwrap();
        assert!((chart.capacity_at(5.0, None).unwrap() - 20000.0).abs() < 1e-9);
    }

    #[test]
    fn a_chart_that_declares_nothing_still_falls_back_to_its_figures() {
        // No unit text anywhere: the magnitude decides, as it always has.
        assert_eq!(matrix_chart().unit, "ton");
        assert_eq!(read_chart(&build_workbook("Chart", &descending_rows())).unwrap().unit, "kg");
    }

    #[test]
    fn a_column_workbook_parses_to_the_references_own_table() {
        let chart = column_chart();
        assert!(!chart.matrix);
        assert!(chart.booms.is_empty());
        assert_eq!(chart.unit, "kg");
        assert_eq!(chart.origin, "Chart.xlsx / Chart sheet / header row 1");
        assert_eq!(chart.rows.len(), 3);
        assert!((chart.rows[0].radius.unwrap() - 5.0).abs() < 1e-9);
        assert!((chart.rows[0].load.unwrap() - 10000.0).abs() < 1e-9);
        assert!((chart.rows[0].boom.unwrap() - 20.0).abs() < 1e-9);
        assert!((chart.capacity_at(10.0, None).unwrap() - 5000.0).abs() < 1e-9);
    }

    #[test]
    fn a_file_that_is_not_a_workbook_is_refused_in_words_an_operator_can_act_on() {
        assert_eq!(read_chart(&[]).unwrap_err().0, "That file was empty.");
        let error = read_chart(b"this is not a spreadsheet").unwrap_err();
        assert!(error.0.contains("not an Excel workbook"), "{error}");
    }

    #[test]
    fn the_boom_column_defaults_to_the_last_one_and_not_the_greatest() {
        let chart = read_chart(&build_workbook("Chart", &descending_rows())).unwrap();
        assert_eq!(available_booms(&chart), vec![31.0, 27.5, 9.8]);
        assert_eq!(selected_boom_index(&chart, None), 2);
        assert!((selected_boom_length(&chart, None).unwrap() - 9.8).abs() < 1e-9);
    }

    #[test]
    fn a_column_workbook_has_no_boom_to_select() {
        let chart = column_chart();
        assert!(available_booms(&chart).is_empty());
        assert_eq!(selected_boom_length(&chart, None), None);
        assert_eq!(selected_boom_index(&chart, None), 0);
    }

    #[test]
    fn the_offered_radii_are_the_ones_this_boom_has_a_capacity_for() {
        let chart = matrix_chart();
        assert_eq!(chart_radii(&chart, Some(31.0)), vec![3.0, 5.0, 10.0, 16.0]);
        assert_eq!(chart_radii(&chart, Some(27.5)), vec![3.0, 5.0, 10.0, 16.0]);
        assert_eq!(chart_radii(&column_chart(), None), vec![5.0, 10.0, 15.0]);
    }

    #[test]
    fn the_suggested_radius_is_the_farthest_that_still_carries_the_lift() {
        let chart = matrix_chart();
        assert!((suggest_radius(&chart, 2000.0, None, SafetyRule::default()).unwrap() - 10.0).abs() < 1e-9);
        assert!((suggest_radius(&chart, 2000.0, Some(27.5), SafetyRule::default()).unwrap() - 10.0).abs() < 1e-9);
        assert!((suggest_radius(&chart, 2000.0, Some(9.8), SafetyRule::default()).unwrap() - 16.0).abs() < 1e-9);
    }

    #[test]
    fn a_declined_suggestion_is_null_rather_than_zero() {
        let chart = matrix_chart();
        assert_eq!(suggest_radius(&chart, 0.0, None, SafetyRule::default()), None);
        assert_eq!(suggest_radius(&chart, 50000.0, None, SafetyRule::default()), None);
    }

    #[test]
    fn the_suggested_radius_follows_the_safety_factor() {
        let chart = matrix_chart();
        // 2,100 kg: the 1.25 rule and the 75% rule need more than the 2,500 kg
        // at 10 m, so they settle at 5 m; the 1.15 rule needs 2,415 kg and can
        // still use 10 m.
        assert_eq!(
            suggest_radius(&chart, 2100.0, None, SafetyRule::Telescopic),
            Some(5.0)
        );
        assert_eq!(
            suggest_radius(&chart, 2100.0, None, SafetyRule::Lattice),
            Some(10.0)
        );
        assert_eq!(
            suggest_radius(&chart, 2100.0, None, SafetyRule::Chart75),
            Some(5.0)
        );
    }

    #[test]
    fn the_offered_radius_for_a_column_workbook_comes_from_its_own_rows() {
        assert!((suggest_radius(&column_chart(), 2000.0, None, SafetyRule::default()).unwrap() - 15.0).abs() < 1e-9);
    }

    #[test]
    fn the_mirrored_entry_carries_three_fields_and_never_the_angle() {
        let matrix = matrix_chart();
        let point = mirrored_point(&matrix, 5.0, None).unwrap();
        assert!((point.0 - 5.0).abs() < 1e-9);
        assert!((point.1 - 5500.0).abs() < 1e-9);
        assert_eq!(point.2, None);
        let column = column_chart();
        let point = mirrored_point(&column, 10.0, None).unwrap();
        assert!((point.0 - 10.0).abs() < 1e-9);
        assert!((point.1 - 5000.0).abs() < 1e-9);
        assert!((point.2.unwrap() - 20.0).abs() < 1e-9);
        assert_eq!(mirrored_point(&matrix, 0.0, None), None);
    }

    #[test]
    fn the_label_names_the_file_the_unit_and_the_boom() {
        assert_eq!(
            chart_label(&matrix_chart(), "Chart.xlsx", None),
            "Chart.xlsx (capacity in ton) \u{2014} read from boom 31 m"
        );
        assert_eq!(
            chart_label(&matrix_chart(), "Chart.xlsx", Some(27.5)),
            "Chart.xlsx (capacity in ton) \u{2014} read from boom 27.5 m"
        );
        assert_eq!(
            chart_label(&column_chart(), "column.xlsx", None),
            "column.xlsx (capacity in kg)"
        );
    }

    #[test]
    fn importing_chooses_the_desktop_boom_and_the_desktop_radius() {
        let chart = matrix_chart();
        let inputs = CraneInputs {
            working_radius: 8.0,
            ..CraneInputs::default()
        };
        let imported = imported_inputs(&inputs, &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        assert_eq!(imported.chart_source, "excel");
        assert!((imported.chart_boom.unwrap() - 31.0).abs() < 1e-9);
        assert_eq!(imported.chart_radii, vec![3.0, 5.0, 10.0, 16.0]);
        assert!((imported.working_radius - 10.0).abs() < 1e-9);
        assert_eq!(
            imported.chart_points,
            vec![(3.0, 7000.0), (5.0, 5500.0), (10.0, 2500.0), (16.0, 1500.0)]
        );
        assert_eq!(imported.rows.len(), 1);
        assert!((imported.rows[0].radius - 10.0).abs() < 1e-9);
        assert!((imported.rows[0].capacity - 2500.0).abs() < 1e-9);
    }

    #[test]
    fn switching_boom_re_asks_the_radius_and_the_figures() {
        let chart = matrix_chart();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        let switched = boom_changed(&imported, &chart, 27.5, 2000.0, SafetyRule::default());
        assert!((switched.chart_boom.unwrap() - 27.5).abs() < 1e-9);
        assert!((switched.working_radius - 10.0).abs() < 1e-9);
        assert_eq!(
            switched.chart_points,
            vec![(3.0, 8500.0), (5.0, 7000.0), (10.0, 3500.0), (16.0, 2000.0)]
        );
        assert_eq!(
            switched.chart_label,
            "Chart.xlsx (capacity in ton) \u{2014} read from boom 27.5 m"
        );
    }

    #[test]
    fn a_boom_with_no_charted_rows_blanks_the_mirror_instead_of_keeping_the_old_one() {
        let chart = read_chart(&build_workbook("Chart", &sparse_matrix_rows())).unwrap();
        let previous = CraneInputs {
            rows: vec![ChartRow {
                radius: 5.0,
                capacity: 15000.0,
                ..ChartRow::default()
            }],
            working_radius: 5.0,
            ..CraneInputs::default()
        };

        let switched = boom_changed(&previous, &chart, 13.3, 2000.0, SafetyRule::default());
        assert!(switched.chart_points.is_empty());
        assert_eq!(switched.rows, vec![ChartRow::default()]);
        assert!((switched.working_radius - previous.working_radius).abs() < 1e-9);
    }

    #[test]
    fn the_bundled_tr350m_workbook_parses_to_its_own_tables() {
        let bytes = include_bytes!("../../docs/examples/TR350M-1-Load-Chart Full.xlsx");
        let chart = read_chart(bytes).unwrap();
        assert!(chart.matrix);
        assert_eq!(chart.booms, vec![9.0, 15.25, 21.5, 27.75, 34.0]);
        assert_eq!(chart.unit, "ton");
        assert_eq!(chart.position, Some((-1.7, 2.8)));
        // The full boom at 5 m and the short boom at 6 m, in kg.
        assert!((chart.capacity_at(5.0, Some(34.0)).unwrap() - 6500.0).abs() < 1e-9);
        assert!((chart.capacity_at(6.0, Some(9.0)).unwrap() - 17500.0).abs() < 1e-9);
        assert_eq!(chart.crane_name.as_deref(), Some("Tadano TR350M-1"));
        assert_eq!(chart.crane_capacity_t, Some(35.0));
        // The jib sheet: two jib lengths, three offset angles each.
        let jibs = jib_options(&chart);
        assert_eq!(jibs.len(), 6);
        assert!((jibs[0].length - 7.2).abs() < 1e-9);
        assert!((jibs[0].offset - 5.0).abs() < 1e-9);
        assert!((jibs[5].length - 12.8).abs() < 1e-9);
        assert!((jibs[5].offset - 45.0).abs() < 1e-9);
    }

    #[test]
    fn a_boom_table_lists_only_its_own_charted_radii() {
        let chart = read_chart(&build_workbook("Chart", &sparse_matrix_rows())).unwrap();
        let (headers, rows) = chart_table(&chart, Some(9.8));
        assert_eq!(headers, vec!["Radius", "Capacity"]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2], vec!["10.00 m", "12,000.00 kg"]);
        // The all-blank column has nothing to list, and nothing to invent.
        assert!(chart_table(&chart, Some(13.3)).1.is_empty());
    }

    #[test]
    fn importing_a_chart_that_cannot_carry_the_lift_starts_at_its_shortest_radius() {
        let bytes = include_bytes!("../../docs/examples/TL-200M-Load-Chart Full.xlsx");
        let chart = read_chart(bytes).unwrap();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "TL-200M", 20350.0, SafetyRule::default());
        // Nothing at the 31 m boom carries 20 350 kg at the 25% margin, so the
        // import starts at the shortest charted radius and the check reports
        // the overload rather than leaving the tab blank.
        assert!((imported.working_radius - 5.0).abs() < 1e-9);
        assert!((imported.rows[0].capacity - 6000.0).abs() < 1e-9);
        let solved = crate::crane::solve_crane(&imported, 20350.0).unwrap();
        assert!((solved.chart_capacity_kg.unwrap() - 6000.0).abs() < 1e-9);
        assert_eq!(solved.capacity_band, Some(crate::calc::UsageState::Over));
    }

    #[test]
    fn the_bundled_tl200m_workbook_parses_to_its_own_tables() {
        let bytes = include_bytes!("../../docs/examples/TL-200M-Load-Chart Full.xlsx");
        let chart = read_chart(bytes).unwrap();
        assert!(chart.matrix);
        assert_eq!(chart.booms, vec![9.8, 13.3, 16.9, 20.4, 23.9, 27.5, 31.0]);
        assert_eq!(chart.unit, "ton");
        assert_eq!(chart.position, Some((-1.6, 2.2)));
        assert!((chart.capacity_at(5.0, Some(9.8)).unwrap() - 14850.0).abs() < 1e-9);
        assert_eq!(chart.crane_name.as_deref(), Some("Tadano TL200M"));
        assert_eq!(chart.crane_capacity_t, Some(20.0));
        let jibs = jib_options(&chart);
        assert_eq!(jibs.len(), 2);
        assert!((jibs[1].length - 8.0).abs() < 1e-9);
        assert!((jibs[1].offset - 30.0).abs() < 1e-9);
    }

    #[test]
    fn typing_in_the_entry_drops_the_workbook_entirely() {
        let chart = matrix_chart();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        let typed = forget_chart(&imported);
        assert!(typed.chart_points.is_empty());
        assert_eq!(typed.chart_source, "");
        assert!(typed.chart_booms.is_empty());
        assert_eq!(typed.chart_boom, None);
        assert!(typed.chart_radii.is_empty());
        assert_eq!(typed.rows.len(), 1);
    }

    #[test]
    fn changing_the_working_radius_writes_through_to_the_entry() {
        let chart = matrix_chart();
        let with_angle = CraneInputs {
            rows: vec![ChartRow {
                angle: 48.0,
                ..ChartRow::default()
            }],
            ..CraneInputs::default()
        };
        let imported = imported_inputs(&with_angle, &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        let changed = radius_changed(&imported, &chart, 3.0);
        assert!((changed.working_radius - 3.0).abs() < 1e-9);
        assert!((changed.rows[0].radius - 3.0).abs() < 1e-9);
        assert!((changed.rows[0].capacity - 7000.0).abs() < 1e-9);
        assert!((changed.rows[0].boom - 31.0).abs() < 1e-9);
        assert!((changed.rows[0].angle - 48.0).abs() < 1e-9);
    }

    #[test]
    fn a_radius_change_re_looks_up_the_capacity_rather_than_keeping_the_old_one() {
        let chart = matrix_chart();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        assert!((radius_changed(&imported, &chart, 3.0).rows[0].capacity - 7000.0).abs() < 1e-9);
        assert!((radius_changed(&imported, &chart, 16.0).rows[0].capacity - 1500.0).abs() < 1e-9);
        assert!((radius_changed(&imported, &chart, 7.0).rows[0].capacity - 4300.0).abs() < 1e-9);
        let at_short_boom = boom_changed(&imported, &chart, 27.5, 2000.0, SafetyRule::default());
        assert!(
            (radius_changed(&at_short_boom, &chart, 3.0).rows[0].capacity - 8500.0).abs() < 1e-9
        );
    }

    #[test]
    fn a_radius_with_no_chartable_capacity_leaves_the_entry_alone() {
        let chart = matrix_chart();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 2000.0, SafetyRule::default());
        let unchanged = radius_changed(&imported, &chart, 0.0);
        assert!((unchanged.rows[0].radius - imported.rows[0].radius).abs() < 1e-9);
        assert!((unchanged.rows[0].capacity - imported.rows[0].capacity).abs() < 1e-9);
    }

    #[test]
    fn a_matrix_workbook_lists_the_column_the_app_is_reading() {
        let (headers, rows) = chart_table(&matrix_chart(), Some(31.0));
        assert_eq!(headers, vec!["Radius", "Capacity"]);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], vec!["3.00 m", "7,000.00 kg"]);
        assert_eq!(rows[1], vec!["5.00 m", "5,500.00 kg"]);
        assert_eq!(rows[2], vec!["10.00 m", "2,500.00 kg"]);
        assert_eq!(rows[3], vec!["16.00 m", "1,500.00 kg"]);
    }

    #[test]
    fn the_listed_column_follows_the_boom_selector() {
        let chart = matrix_chart();
        let (_, rows) = chart_table(&chart, Some(27.5));
        assert_eq!(rows[0], vec!["3.00 m", "8,500.00 kg"]);
        assert_eq!(rows[1], vec!["5.00 m", "7,000.00 kg"]);
        assert_eq!(rows[2], vec!["10.00 m", "3,500.00 kg"]);
        assert_eq!(rows[3], vec!["16.00 m", "2,000.00 kg"]);
        for asked in [Some(9.8), Some(20.4), Some(31.0), None] {
            let (_, listed) = chart_table(&chart, asked);
            for (index, radius) in [3.0, 5.0, 10.0, 16.0].iter().enumerate() {
                let expected = fmt(Some(chart.capacity_at(*radius, asked).unwrap()), 2, "kg");
                assert_eq!(listed[index][1], expected, "boom {asked:?} at {radius}");
            }
        }
    }

    #[test]
    fn a_column_workbook_lists_its_own_three_columns_including_the_boom() {
        let (headers, rows) = chart_table(&column_chart(), None);
        assert_eq!(headers, vec!["Radius", "Load", "Boom"]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], vec!["5.00 m", "10,000.00 kg", "20.00 m"]);
        assert_eq!(rows[1], vec!["10.00 m", "5,000.00 kg", "20.00 m"]);
        assert_eq!(rows[2], vec!["15.00 m", "2,500.00 kg", "20.00 m"]);
    }

    fn t(value: &str) -> Option<CellValue> {
        Some(CellValue::Text(value.to_string()))
    }

    fn n(value: f64) -> Option<CellValue> {
        Some(CellValue::Number(value))
    }

    fn new_format_rows() -> Vec<Vec<FixtureCell>> {
        let mut rows = matrix_rows();
        rows.push(vec![S("Crane location on axis (X, Y)")]);
        rows.push(vec![S("-1.7,2.8")]);
        rows.push(vec![S("Boom angle (°)"), S("Jib 7.2 m"), S(""), S(""), S("Jib 12.8 m")]);
        rows.push(vec![S(""), S("5°"), S("25°"), S("45°"), S("5°"), S("25°"), S("45°")]);
        rows.push(vec![N(83.0), N(3.0), N(1.8), N(1.3), N(2.0), N(1.05), N(0.7)]);
        rows.push(vec![N(45.0), N(0.6), N(0.55), N(0.55), N(0.5), N(0.45), N(0.4)]);
        rows
    }

    #[test]
    fn the_new_format_position_is_read_from_its_label() {
        let below = vec![
            vec![t("TOTAL RATED LOADS")],
            vec![t("Crane location on axis (X, Y)"), None],
            vec![t("-1.7,2.8")],
        ];
        assert_eq!(find_position(&below), Some((-1.7, 2.8)));

        let inline = vec![vec![t("Crane location on axis (X, Y)"), t("-2.5, 1.0")]];
        assert_eq!(find_position(&inline), Some((-2.5, 1.0)));

        let two_cells = vec![
            vec![t("Crane location on axis (X, Y)")],
            vec![n(-1.7), n(2.8)],
        ];
        assert_eq!(find_position(&two_cells), Some((-1.7, 2.8)));

        assert_eq!(find_position(&[vec![t("nothing here")]]), None);
    }

    #[test]
    fn the_jib_sheet_parses_to_length_by_offset_tables() {
        let rows = vec![
            vec![t("TOTAL RATED LOADS — With outriggers fully extended (360°), Unit: ton")],
            vec![t(
                "TR-350M-1  |  JIB load chart  |  rows = boom angle (°), columns = jib length × jib offset angle",
            )],
            vec![t("Boom angle (°)"), t("Jib 7.2 m"), None, None, t("Jib 12.8 m")],
            vec![None, t("5°"), t("25°"), t("45°"), t("5°"), t("25°"), t("45°")],
            vec![n(83.0), n(3.0), n(1.8), n(1.3), n(2.0), n(1.05), n(0.7)],
            vec![n(45.0), n(0.6), n(0.55), n(0.55), n(0.5), n(0.45), n(0.4)],
        ];
        let columns = parse_jib_sheet(&rows).unwrap();
        assert_eq!(columns.len(), 6);
        assert_eq!(columns[0].length, 7.2);
        assert_eq!(columns[0].offset, 5.0);
        assert_eq!(columns[0].points, vec![(45.0, 600.0), (83.0, 3000.0)]);
        assert_eq!(columns[5].length, 12.8);
        assert_eq!(columns[5].offset, 45.0);
        assert_eq!(columns[5].points, vec![(45.0, 400.0), (83.0, 700.0)]);

        // A sheet that is not a jib chart stays out of the way.
        assert_eq!(parse_jib_sheet(&[vec![t("Radius"), n(9.8), n(13.3)]]), None);
    }

    #[test]
    fn a_workbook_carries_its_position_and_jib_tables_into_the_chart() {
        let chart = read_chart(&build_workbook("Chart", &new_format_rows())).unwrap();
        assert_eq!(chart.position, Some((-1.7, 2.8)));
        assert_eq!(chart.jib_columns.len(), 6);
        assert_eq!(jib_options(&chart).len(), 6);
        assert_eq!(
            jib_points(&chart, Some(7.2), Some(25.0)),
            vec![(45.0, 550.0), (83.0, 1800.0)]
        );
    }

    #[test]
    fn a_workbook_without_the_new_extras_keeps_them_empty() {
        let chart = matrix_chart();
        assert_eq!(chart.position, None);
        assert!(chart.jib_columns.is_empty());
    }

    #[test]
    fn importing_keeps_the_longest_main_boom_and_offers_the_jib_tables() {
        let mut rows = descending_rows();
        rows.push(vec![S("Crane location on axis (X, Y)")]);
        rows.push(vec![S("-1.7,2.8")]);
        rows.push(vec![S("Boom angle (°)"), S("Jib 7.2 m"), S(""), S(""), S("Jib 12.8 m")]);
        rows.push(vec![S(""), S("5°"), S("25°"), S("45°"), S("5°"), S("25°"), S("45°")]);
        rows.push(vec![N(83.0), N(3.0), N(1.8), N(1.3), N(2.0), N(1.05), N(0.7)]);
        rows.push(vec![N(45.0), N(0.6), N(0.55), N(0.55), N(0.5), N(0.45), N(0.4)]);
        let chart = read_chart(&build_workbook("Chart", &rows)).unwrap();
        let inputs = imported_inputs(&CraneInputs::default(), &chart, "TR350M-1.xlsx", 2000.0, SafetyRule::default());
        // The longest boom (31) wins, not the last workbook entry (9.8).
        assert_eq!(inputs.chart_boom, Some(31.0));
        assert_eq!(inputs.chart_position, Some((-1.7, 2.8)));
        assert_eq!(inputs.chart_jibs.len(), 6);
        assert_eq!(inputs.jib_config, "boom");
        assert!(inputs.chart_jib_points.is_empty());
        assert_eq!(inputs.boom_angle_deg, None);
    }

    #[test]
    fn changing_the_radius_clears_the_graphs_published_angle() {
        let chart = matrix_chart();
        let inputs = CraneInputs {
            boom_angle_deg: Some(55.0),
            ..imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 2000.0, SafetyRule::default())
        };
        let updated = radius_changed(&inputs, &chart, 10.0);
        assert_eq!(updated.boom_angle_deg, None);
        assert!((updated.working_radius - 10.0).abs() < 1e-9);
    }

    #[test]
    fn choosing_a_jib_column_loads_its_points() {
        let chart = read_chart(&build_workbook("Chart", &new_format_rows())).unwrap();
        let inputs = CraneInputs {
            boom_angle_deg: Some(70.0),
            ..imported_inputs(&CraneInputs::default(), &chart, "TR350M-1.xlsx", 2000.0, SafetyRule::default())
        };
        let selected = jib_changed(&inputs, &chart, "boom_jib", Some(7.2), Some(25.0), 0.0, SafetyRule::default());
        assert_eq!(selected.jib_config, "boom_jib");
        assert_eq!(selected.jib_length, Some(7.2));
        assert_eq!(selected.jib_offset, Some(25.0));
        assert_eq!(selected.chart_jib_points, vec![(45.0, 550.0), (83.0, 1800.0)]);
        // No lift to meet: nothing is suggested.
        assert_eq!(selected.boom_angle_deg, None);

        let back = jib_changed(&selected, &chart, "boom", None, None, 0.0, SafetyRule::default());
        assert_eq!(back.jib_config, "boom");
        assert!(back.chart_jib_points.is_empty());
        assert_eq!(back.jib_length, None);
    }

    #[test]
    fn returning_to_the_main_boom_restores_the_radius_basis() {
        let chart = read_chart(&build_workbook("Chart", &new_format_rows())).unwrap();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 500.0, SafetyRule::default());
        // The import's own rule: the farthest charted radius within the 25% margin.
        assert_eq!(imported.working_radius, 16.0);
        // A jib selection moves the crane tab onto the jib's angle basis: the
        // working radius follows the assembly, and the row mirrors the jib's
        // capacity at the suggested angle.
        let mut selected =
            jib_changed(&imported, &chart, "boom_jib", Some(7.2), Some(25.0), 500.0, SafetyRule::default());
        assert_eq!(selected.boom_angle_deg, Some(83.0));
        selected.working_radius = 24.0;
        selected.rows[0].radius = 24.0;
        selected.rows[0].capacity = 1800.0;

        // Switching back to the main boom must not keep the jib's radius or
        // its angle: the main boom is read by working radius, and the import's
        // rule applies again.
        let back = jib_changed(&selected, &chart, "boom", None, None, 500.0, SafetyRule::default());
        assert_eq!(back.jib_config, "boom");
        assert_eq!(back.jib_length, None);
        assert_eq!(back.jib_offset, None);
        assert!(back.chart_jib_points.is_empty());
        assert_eq!(back.boom_angle_deg, None);
        assert_eq!(back.working_radius, 16.0);
        assert_eq!(back.rows[0].radius, 16.0);
        assert!((back.rows[0].capacity - 1500.0).abs() < 1e-9);
    }

    #[test]
    fn returning_to_the_main_boom_without_a_lift_keeps_a_sane_radius() {
        let chart = read_chart(&build_workbook("Chart", &new_format_rows())).unwrap();
        let imported = imported_inputs(&CraneInputs::default(), &chart, "Chart.xlsx", 0.0, SafetyRule::default());
        let mut selected = jib_changed(&imported, &chart, "boom_jib", Some(7.2), Some(25.0), 0.0, SafetyRule::default());
        // The solver put the hook where the jib angle reaches.
        selected.working_radius = 24.0;
        // No lift to meet: the suggestion declines and the radius the hook is
        // already at is kept, exactly as the import's own rule does.
        let back = jib_changed(&selected, &chart, "boom", None, None, 0.0, SafetyRule::default());
        assert_eq!(back.boom_angle_deg, None);
        assert_eq!(back.working_radius, 24.0);
    }

    #[test]
    fn the_suggested_jib_angle_follows_the_safety_factor() {
        let points = vec![
            (45.0, 400.0),
            (50.0, 600.0),
            (55.0, 800.0),
            (60.0, 1000.0),
            (65.0, 1500.0),
        ];
        // 800 kg: 1.15 needs 920 kg and can use 60 deg (1,000 kg); 75% of the
        // chart needs 1,066.67 kg, so only 65 deg (1,500 kg) carries it.
        assert_eq!(
            suggest_jib_angle(&points, 800.0, SafetyRule::Lattice),
            Some(60.0)
        );
        assert_eq!(
            suggest_jib_angle(&points, 800.0, SafetyRule::Chart75),
            Some(65.0)
        );
    }

    #[test]
    fn the_suggested_jib_angle_is_the_farthest_that_still_carries_the_lift() {
        let points = vec![
            (45.0, 400.0),
            (50.0, 600.0),
            (55.0, 800.0),
            (60.0, 1000.0),
            (65.0, 1500.0),
        ];
        // Gross 1000 kg needs 1333.33 kg; the farthest reach that carries it
        // is the smallest charted angle meeting the requirement.
        assert_eq!(suggest_jib_angle(&points, 1000.0, SafetyRule::default()), Some(65.0));
        // Gross 400 kg needs 533.33 kg: 50 deg.
        assert_eq!(suggest_jib_angle(&points, 400.0, SafetyRule::default()), Some(50.0));
        // Nothing carries the largest lift; no lift, no suggestion.
        assert_eq!(suggest_jib_angle(&points, 100000.0, SafetyRule::default()), None);
        assert_eq!(suggest_jib_angle(&points, 0.0, SafetyRule::default()), None);
    }

    #[test]
    fn choosing_a_jib_configuration_suggests_an_angle_that_passes_the_75_rule() {
        let chart = read_chart(&build_workbook("Chart", &new_format_rows())).unwrap();
        // Gross 500 kg needs 666.67 kg of chart. The 7.2 m @ 25 deg jib
        // carries 1800 kg at 83 deg and 550 kg at 45 deg, so 83 deg is the
        // only charted angle that passes.
        let selected =
            jib_changed(&CraneInputs::default(), &chart, "boom_jib", Some(7.2), Some(25.0), 500.0, SafetyRule::default());
        assert_eq!(selected.boom_angle_deg, Some(83.0));
    }

    fn workbook_with_sheet(cells: &str) -> Vec<u8> {
        use std::io::Write;
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default();
            let mut add = |name: &str, body: &str| {
                zip.start_file(name, options).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            };
            add(
                "[Content_Types].xml",
                r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
            );
            add(
                "_rels/.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            );
            add(
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            );
            add(
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            );
            add("xl/worksheets/sheet1.xml", cells);
            zip.finish().unwrap();
        }
        buffer.into_inner()
    }

    #[test]
    fn a_sheet_that_claims_the_whole_grid_is_refused_instead_of_allocated() {
        // Two cells at opposite corners declare 16384 x 1048576 cells. The
        // parser must refuse before it materialises the rectangle.
        let bytes = workbook_with_sheet(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:XFD1048576"/><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="XFD1"><v>2</v></c></row></sheetData></worksheet>"#,
        );
        let error = read_xlsx(&bytes, DEFAULT_MAX_ROWS).expect_err("a huge used area must be refused");
        assert!(error.contains("larger than a load chart"), "{error}");

        // A declared dimension on its own allocates nothing: the reader streams
        // and the row ceiling cuts the sheet at max_rows.
        let tall = workbook_with_sheet(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:XFD1048576"/><sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="1048576"><c r="A1"><v>2</v></c></row></sheetData></worksheet>"#,
        );
        let sheets = read_xlsx(&tall, DEFAULT_MAX_ROWS).expect("a tall sheet is cut, not allocated");
        assert_eq!(sheets[0].rows.len(), 1, "rows beyond the ceiling are dropped");
    }

    #[test]
    fn a_small_sheet_is_read_with_its_cells_in_place() {
        let bytes = workbook_with_sheet(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row><row r="2"><c r="B2"><v>3</v></c></row></sheetData></worksheet>"#,
        );
        let sheets = read_xlsx(&bytes, DEFAULT_MAX_ROWS).expect("a normal sheet parses");
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0].rows[0][0], Some(CellValue::Number(1.0)));
        assert_eq!(sheets[0].rows[1][1], Some(CellValue::Number(3.0)));
        assert_eq!(sheets[0].rows[0][1], Some(CellValue::Number(2.0)));
    }

    #[test]
    fn a_workbook_over_the_size_ceiling_is_refused_before_it_is_read() {
        let dir = std::env::temp_dir().join(format!("lpc-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.xlsx");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_CHART_BYTES as u64 + 1)
            .unwrap();
        let error = read_chart_file(&path).expect_err("an oversized workbook must be refused");
        assert!(error.0.contains("larger than 24 MB"), "{}", error.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_suggested_radius_follows_a_rule_change_but_a_chosen_one_does_not() {
        let chart = matrix_chart();
        // At 2,100 kg the 1.25 rule suggests 5 m (2,500 kg is too little at
        // 10 m); the 1.15 rule suggests 10 m (it needs 2,415 kg).
        let imported = imported_inputs(
            &CraneInputs::default(),
            &chart,
            "Chart.xlsx",
            2100.0,
            SafetyRule::Telescopic,
        );
        assert_eq!(imported.working_radius, 5.0);
        let followed = resuggested(
            &imported,
            &chart,
            2100.0,
            SafetyRule::Telescopic,
            SafetyRule::Lattice,
        );
        assert_eq!(followed.working_radius, 10.0);
        assert_eq!(followed.rows[0].radius, 10.0);
        assert_eq!(followed.rows[0].capacity, 2500.0);

        // A radius the operator chose is their decision, not the rule's.
        let chosen = radius_changed(&imported, &chart, 16.0);
        let kept = resuggested(
            &chosen,
            &chart,
            2100.0,
            SafetyRule::Telescopic,
            SafetyRule::Lattice,
        );
        assert_eq!(kept.working_radius, 16.0);
    }

    #[test]
    fn a_manual_entry_is_not_a_suggestion_and_does_not_move() {
        let chart = matrix_chart();
        let imported = imported_inputs(
            &CraneInputs::default(),
            &chart,
            "Chart.xlsx",
            2100.0,
            SafetyRule::Telescopic,
        );
        let manual = forget_chart(&imported);
        let kept = resuggested(
            &manual,
            &chart,
            2100.0,
            SafetyRule::Telescopic,
            SafetyRule::Lattice,
        );
        assert_eq!(kept.working_radius, manual.working_radius);
        assert_eq!(kept.chart_source, "");
    }

    #[test]
    fn a_suggested_jib_angle_follows_a_rule_change() {
        let chart = read_chart(&build_workbook("Chart", &new_format_rows())).unwrap();
        let imported = imported_inputs(
            &CraneInputs::default(),
            &chart,
            "TR350M-1.xlsx",
            460.0,
            SafetyRule::Telescopic,
        );
        // The 45 deg column carries 550 kg. At 460 kg the lattice rule needs
        // 529 kg, so it suggests 45 deg; the 1.25 rule needs 575 kg, so it
        // moves to the 83 deg column (1,800 kg).
        let lattice = jib_changed(
            &imported,
            &chart,
            "boom_jib",
            Some(7.2),
            Some(25.0),
            460.0,
            SafetyRule::Lattice,
        );
        assert_eq!(lattice.boom_angle_deg, Some(45.0));
        let followed = resuggested(
            &lattice,
            &chart,
            460.0,
            SafetyRule::Lattice,
            SafetyRule::Telescopic,
        );
        assert_eq!(followed.boom_angle_deg, Some(83.0));
        assert_eq!(followed.rows[0].angle, 83.0);

        // An angle the operator chose is theirs, exactly like the radius.
        let chosen = CraneInputs {
            boom_angle_deg: Some(90.0),
            ..lattice.clone()
        };
        let kept = resuggested(
            &chosen,
            &chart,
            460.0,
            SafetyRule::Lattice,
            SafetyRule::Telescopic,
        );
        assert_eq!(kept.boom_angle_deg, Some(90.0));
    }


}
