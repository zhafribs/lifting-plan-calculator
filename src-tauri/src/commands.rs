//! The Tauri command surface: everything the UI can ask the engine to do.

use std::path::Path;
use std::sync::Mutex;
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::crane::{solve_crane_with, CraneInputs};
use crate::dto::{build_catalog, table_for, AppState, Catalog, ChartImport, ChartTable, PlanSignoff, SolveAll};
use crate::excel::{
    self, boom_changed, forget_chart, imported_inputs, radius_changed, LoadChartData,
};use crate::nonuniform::{solve_nonuniform_with, NonuniformResult};
use crate::outrigger::solve_outrigger;
use crate::report::{build_report_html, wrap_katex_with, ReportInputs};
use crate::sling::solve_one_leg;

/// The parsed workbook behind the current import, held for the boom and radius
/// updates that re-read it, plus the one path the app has agreed to read next.
pub struct ChartHolder {
    pub chart: Mutex<Option<LoadChartData>>,
    /// The path the file picker (or the `--chart=` hook) returned. `import_chart`
    /// accepts only this path, once, so the webview cannot name any file it likes.
    pub grant: Mutex<Option<String>>,
}

impl ChartHolder {
    pub fn new() -> Self {
        Self {
            chart: Mutex::new(None),
            grant: Mutex::new(None),
        }
    }
}

impl Default for ChartHolder {
    fn default() -> Self {
        Self::new()
    }
}

// A tiny envelope so the UI can read the app's identity without a second
// round trip. `start_screen` lets a launcher open a named screen directly
// (`--screen=crane`), which is also how the UI is smoke-tested. `start_hitch`
// lands the uniform tab on a chosen sling arrangement (`--sling-hitch=round_choke`).
// `start_chart` imports a load-chart workbook at launch (`--chart=path.xlsx`),
// which is how the workbook-driven screens are smoke-tested; `chart_radius`
// lands that workbook on a chosen working radius (`--chart-radius=12`). The
// update banner has its own QA hook (`--update-check-version=1.0.0`) read by
// `update::check_update`. `platform_preview` forces the Windows Fluent layout
// on another OS (`--platform-preview=windows`) for layout QA; `accent` is the
// live Windows accent colour, or `None` where the system value cannot be read.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AppInfo {
    pub app_name: String,
    pub version: String,
    /// `std::env::consts::OS`: "windows", "linux", "macos".
    pub platform: String,
    pub start_screen: Option<String>,
    pub start_hitch: Option<String>,
    pub start_chart: Option<String>,
    pub chart_radius: Option<String>,
    pub platform_preview: Option<String>,
    pub accent: Option<String>,
}

#[tauri::command]
pub fn app_info(holder: tauri::State<'_, ChartHolder>) -> AppInfo {
    let start_screen = std::env::args()
        .find_map(|argument| argument.strip_prefix("--screen=").map(str::to_string));
    let start_hitch = std::env::args()
        .find_map(|argument| argument.strip_prefix("--sling-hitch=").map(str::to_string));
    let start_chart = std::env::args()
        .find_map(|argument| argument.strip_prefix("--chart=").map(str::to_string));
    // The command-line hook is a legitimate source of one path, exactly like
    // the picker.
    if let Some(path) = &start_chart {
        *holder.grant.lock().expect("chart holder poisoned") = Some(path.clone());
    }
    let chart_radius = std::env::args()
        .find_map(|argument| argument.strip_prefix("--chart-radius=").map(str::to_string));
    // A layout-only preview flag: it changes the frontend platform marker and
    // never feeds the updater, so Linux QA can see the Fluent shell.
    let platform_preview = std::env::args()
        .find_map(|argument| argument.strip_prefix("--platform-preview=").map(str::to_string));
    #[cfg(target_os = "windows")]
    let accent = crate::theme_windows::system_accent();
    #[cfg(not(target_os = "windows"))]
    let accent = None;
    AppInfo {
        app_name: "Lifting Plan Calculator".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
        start_screen,
        start_hitch,
        start_chart,
        chart_radius,
        platform_preview,
        accent,
    }
}

#[tauri::command]
pub fn catalog() -> Catalog {
    build_catalog()
}

/// A tiny breadcrumb channel for the frontend: anything it logs lands in
/// The scheme the operator chose and the accent the desktop publishes.
#[tauri::command]
pub fn appearance() -> crate::appearance::Appearance {
    crate::appearance::current()
}

/// Remember a scheme choice; "system" hands the decision back to the desktop.
#[tauri::command]
pub fn set_theme_preference(preference: String) -> Result<(), String> {
    crate::appearance::set_preference(&preference)
}

/// Remember a curated palette choice; "desktop" hands it back to the desktop.
#[tauri::command]
pub fn set_palette_choice(palette: String) -> Result<(), String> {
    crate::appearance::set_palette(&palette)
}

/// The native window theme for a scheme name. `None` means "follow the system",
/// which is what DWM expects for the default.
fn window_theme(scheme: &str) -> Option<tauri::Theme> {
    match scheme {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    }
}

/// Give the native window chrome the same scheme the shell painted. Windows
/// draws the title bar and Mica from the system theme; without this, an in-app
/// override changes the page but leaves the chrome on the desktop's scheme.
/// Other platforms are a no-op here: their window theme is app-wide and follows
/// the desktop, not this screen.
#[tauri::command]
pub fn set_window_theme(window: tauri::WebviewWindow, scheme: String) -> Result<(), String> {
    let theme = window_theme(&scheme);
    #[cfg(target_os = "windows")]
    window.set_theme(theme).map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, theme);
    }
    Ok(())
}

/// `~/.cache/lifting-plan-calculator/ui.log`, which is how startup problems are
/// diagnosed when the window itself cannot say what went wrong.
#[tauri::command]
pub fn log_ui_event(line: String) {
    let path = std::env::var("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache")
        })
        .join("lifting-plan-calculator")
        .join("ui.log");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        // Keep the breadcrumb log small: start over once it passes 64 kB.
        if file.metadata().map(|meta| meta.len() > 64 * 1024).unwrap_or(false) {
            let _ = std::fs::write(&path, b"");
            let _ = writeln!(file, "-- log rotated --");
        }
        let _ = writeln!(file, "{line}");
    }
    eprintln!("ui: {line}");
}

fn solve_all_internal(state: &AppState) -> SolveAll {
    let totals = state.totals();
    let line_weights: Vec<f64> = state.load_items.iter().map(|item| item.weight()).collect();
    let tackle_subtotals: Vec<f64> = state
        .tackle_items
        .iter()
        .map(|item| item.subtotal())
        .collect();

    let crane = match solve_crane_with(&state.crane, totals.gross, state.safety) {
        Ok(result) => crate::dto::Section::solved(result),
        Err(error) => crate::dto::Section::failed(error.0),
    };

    let outrigger = match solve_outrigger(&state.outrigger) {
        Ok(result) => crate::dto::Section::solved(result),
        Err(error) => crate::dto::Section::failed(error.0),
    };

    let sling = match solve_one_leg(&state.sling, totals.gross) {
        Ok(result) => crate::dto::Section::solved(result),
        Err(error) => crate::dto::Section::failed(error.0),
    };

    let nonuniform = match solve_nonuniform_with(&state.nonuniform, totals.gross, state.safety) {
        Ok(result) => crate::dto::Section::solved(result),
        Err(error) => crate::dto::Section::failed(error.0),
    };

    let tandem = match solve_nonuniform_with(&state.tandem, totals.gross, state.safety) {
        Ok(result) => crate::dto::Section::solved(result),
        Err(error) => crate::dto::Section::failed(error.0),
    };

    SolveAll {
        totals,
        line_weights,
        tackle_subtotals,
        crane,
        outrigger,
        sling,
        nonuniform,
        tandem,
    }
}

#[tauri::command]
pub fn solve_all(state: AppState) -> SolveAll {
    solve_all_internal(&state)
}

/// Open the workbook picker. Returns the chosen path, or None when cancelled.
#[tauri::command]
pub async fn pick_chart_file(
    holder: tauri::State<'_, ChartHolder>,
) -> Result<Option<String>, String> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Open Excel load chart")
        .add_filter("Excel workbook", &["xlsx"])
        .add_filter("All files", &["*"])
        .pick_file()
        .await;
    let path = handle.map(|file| file.path().to_string_lossy().to_string());
    if let Some(path) = &path {
        *holder.grant.lock().expect("chart holder poisoned") = Some(path.clone());
    }
    Ok(path)
}

/// Read a workbook, apply it to the crane form, and remember it for the boom
/// and radius controls.
#[tauri::command]
pub fn import_chart(
    holder: tauri::State<'_, ChartHolder>,
    state: AppState,
    path: String,
) -> Result<ChartImport, String> {
    claim_grant(&holder, &path)?;
    let chart = excel::read_chart_file(Path::new(&path)).map_err(|error| error.0)?;
    let name = Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "workbook.xlsx".to_string());
    let gross = state.totals().gross;
    let crane = imported_inputs(&state.crane, &chart, &name, gross, state.safety);
    let table = table_for(&chart, crane.chart_boom);
    *holder.chart.lock().expect("chart holder poisoned") = Some(chart);
    Ok(ChartImport { crane, table })
}

/// The actions the crane tab can take against the held workbook.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChartAction {
    Boom {
        boom: f64,
        gross: f64,
        #[serde(default)]
        safety: crate::calc::SafetyRule,
    },
    Radius { radius: f64 },
    /// The safety rule changed: re-run the chart's suggestion under the new
    /// rule, but only while the value is still the old rule's suggestion.
    Resafety {
        safety: crate::calc::SafetyRule,
        previous: crate::calc::SafetyRule,
        #[serde(default)]
        gross: f64,
    },
    Jib {
        config: String,
        length: Option<f64>,
        offset: Option<f64>,
        #[serde(default)]
        gross: f64,
        #[serde(default)]
        safety: crate::calc::SafetyRule,
    },
    Forget,
    Manual { row: crate::crane::ChartRow },
}

/// The crane form after a chart control changed, plus the display table when
/// there is still a workbook behind it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ChartUpdate {
    pub crane: CraneInputs,
    pub table: Option<ChartTable>,
}

#[tauri::command]
pub fn chart_update(
    holder: tauri::State<'_, ChartHolder>,
    crane: CraneInputs,
    action: ChartAction,
) -> Result<ChartUpdate, String> {
    match action {
        ChartAction::Forget => Ok(ChartUpdate {
            crane: forget_chart(&crane),
            table: None,
        }),
        ChartAction::Manual { row } => Ok(ChartUpdate {
            crane: excel::manual_edit(&crane, row),
            table: None,
        }),
        ChartAction::Jib {
            config,
            length,
            offset,
            gross,
            safety,
        } => {
            let guard = holder.chart.lock().expect("chart holder poisoned");
            let chart = guard.as_ref().ok_or("No workbook is loaded.")?;
            Ok(ChartUpdate {
                crane: excel::jib_changed(&crane, chart, &config, length, offset, gross, safety),
                table: None,
            })
        }
        ChartAction::Boom {
            boom,
            gross,
            safety,
        } => {
            let guard = holder.chart.lock().expect("chart holder poisoned");
            let chart = guard.as_ref().ok_or("No workbook is loaded.")?;
            let updated = boom_changed(&crane, chart, boom, gross, safety);
            let table = table_for(chart, updated.chart_boom);
            Ok(ChartUpdate {
                crane: updated,
                table: Some(table),
            })
        }
        ChartAction::Resafety {
            safety,
            previous,
            gross,
        } => {
            let guard = holder.chart.lock().expect("chart holder poisoned");
            let chart = guard.as_ref().ok_or("No workbook is loaded.")?;
            let updated = excel::resuggested(&crane, chart, gross, previous, safety);
            Ok(ChartUpdate {
                crane: updated,
                table: None,
            })
        }
        ChartAction::Radius { radius } => {
            let guard = holder.chart.lock().expect("chart holder poisoned");
            let chart = guard.as_ref().ok_or("No workbook is loaded.")?;
            let updated = radius_changed(&crane, chart, radius);
            let table = table_for(chart, updated.chart_boom);
            Ok(ChartUpdate {
                crane: updated,
                table: Some(table),
            })
        }
    }
}

/// The full report page, with the sections the caller asked for.
// The arguments mirror the screen's call one for one; a wrapper struct would
// only move the same list somewhere else.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn build_report(
    state: AppState,
    include: Vec<String>,
    issued_at: String,
    signoff: PlanSignoff,
    working_diagram: Option<String>,
    diagram_scale: Option<f64>,
    footer_center: Option<String>,
    margins: Option<crate::report::PageMargins>,
    page_breaks: Option<Vec<String>>,
) -> String {
    let solved = solve_all_internal(&state);
    let tandem = match solved.tandem.result {
        Some(NonuniformResult::Tandem(result)) => Some(result),
        _ => None,
    };
    let inputs = ReportInputs {
        totals: solved.totals,
        crane: solved.crane.result,
        outrigger: solved.outrigger.result,
        outrigger_error: solved.outrigger.error,
        sling: solved.sling.result,
        nonuniform: solved.nonuniform.result,
        nonuniform_error: solved.nonuniform.error,
        tandem,
        tandem_error: solved.tandem.error,
        crane_error: solved.crane.error,
        load_items: state.load_items.clone(),
        tackle_items: state.tackle_items.clone(),
        signoff,
        issued_at: Some(issued_at).filter(|value| !value.is_empty()),
        working_diagram,
        diagram_scale: Some(diagram_scale.unwrap_or(100.0).clamp(25.0, 100.0)),
        footer_center,
        page_breaks: page_breaks.unwrap_or_default(),
    };
    wrap_katex_with(
        &build_report_html(&inputs, &include),
        margins.unwrap_or_default(),
    )
}

/// Save the plan as a versioned JSON file. The same validation that guards an
/// open runs here, so the app cannot write a file it would refuse to open.
#[tauri::command]
pub async fn save_plan(
    state: AppState,
    report: crate::plan::PlanReport,
    suggested_name: String,
) -> Result<Option<String>, String> {
    let suggested_name = report_file_name(&suggested_name);
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Save lifting plan")
        .set_file_name(&suggested_name)
        .add_filter("Lifting plan", &["json"])
        .save_file()
        .await;
    let Some(handle) = handle else {
        return Ok(None);
    };
    let mut target = handle.path().to_path_buf();
    if !target
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        target.set_extension("json");
    }

    let plan = crate::plan::PlanFile {
        format: crate::plan::FORMAT.to_string(),
        version: crate::plan::VERSION,
        state,
        report,
    };
    let bytes = plan.to_bytes()?;
    write_bytes(&bytes, &target, "plan")?;
    Ok(Some(target.to_string_lossy().to_string()))
}

/// Read a plan the operator chooses. The file is untrusted: it is size-capped,
/// parsed and validated before any of it reaches the app.
#[tauri::command]
pub async fn open_plan() -> Result<Option<crate::plan::PlanFile>, String> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Open lifting plan")
        .add_filter("Lifting plan", &["json"])
        .add_filter("All files", &["*"])
        .pick_file()
        .await;
    let Some(handle) = handle else {
        return Ok(None);
    };
    let path = handle.path().to_path_buf();
    let size = std::fs::metadata(&path)
        .map_err(|error| format!("That plan could not be read: {error}"))?
        .len();
    if size > crate::plan::MAX_BYTES {
        return Err("That plan file is larger than 4 MB.".to_string());
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("That plan could not be read: {error}"))?;
    crate::plan::PlanFile::parse(&bytes).map(Some)
}

/// Save the report beside a copy of its KaTeX assets, so the file typesets its
/// equations wherever it is opened. Returns the chosen path, or None when the
/// dialog was cancelled.
#[tauri::command]
pub async fn save_report(
    app: tauri::AppHandle,
    html: String,
    suggested_name: String,
) -> Result<Option<String>, String> {
    let suggested_name = report_file_name(&suggested_name);
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Save lifting plan report")
        .set_file_name(&suggested_name)
        .add_filter("HTML page", &["html"])
        .save_file()
        .await;
    let Some(handle) = handle else {
        return Ok(None);
    };
    let mut target = handle.path().to_path_buf();
    if !target
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("html"))
        .unwrap_or(false)
    {
        target.set_extension("html");
    }
    let Some(parent) = target.parent() else {
        return Err("That destination cannot be written to.".to_string());
    };
    let stem = target
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "lifting-plan".to_string());
    let asset_folder = format!("{stem}_assets");

    // Rewrite the wrapper's asset references to the sibling folder, then write
    // the known KaTeX files there from the assets embedded in the binary.
    let rewritten = html.replace(
        "vendor/katex/",
        &format!("{asset_folder}/katex/"),
    );
    // The page is written beside the target and moved into place only when it
    // is complete, so a failed save never truncates the previous report.
    sweep_stale_attempts(&target);
    let staging = staged_path(&target);
    let _ = std::fs::remove_file(&staging);
    std::fs::write(&staging, rewritten).map_err(|error| {
        let _ = std::fs::remove_file(&staging);
        format!("The report could not be saved: {error}")
    })?;
    move_into_place(&staging, &target, "report")?;

    let resolver = app.asset_resolver();
    let katex_dir = parent.join(&asset_folder).join("katex");
    std::fs::create_dir_all(katex_dir.join("fonts"))
        .map_err(|error| format!("The report assets could not be saved: {error}"))?;
    for file in crate::dto::KATEX_FILES {
        // The asset resolver may key embedded files with or without a leading
        // slash depending on the bundle; try both before giving up.
        let bare = format!("vendor/katex/{file}");
        let rooted = format!("/{bare}");
        let asset = resolver
            .get(bare.clone())
            .or_else(|| resolver.get(rooted));
        if let Some(asset) = asset {
            let destination = katex_dir.join(file);
            std::fs::write(&destination, asset.bytes)
                .map_err(|error| format!("The report assets could not be saved: {error}"))?;
        }
    }
    Ok(Some(target.to_string_lossy().to_string()))
}

/// The environment an AppImage injects for its own bundled GTK and glibc.
///
/// A system program started with these loads the AppImage's libraries and dies
/// on a symbol mismatch — system Chromium reported "undefined symbol:
/// BrotliDecoderAttachDictionary", which looked exactly like "not installed".
/// Every external program this module starts is handed a clean environment.
const APPIMAGE_ENV: [&str; 13] = [
    "APPDIR",
    "ARGV0",
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "GTK_DATA_PREFIX",
    "GTK_THEME",
    "GTK_EXE_PREFIX",
    "GTK_PATH",
    "GTK_IM_MODULE_FILE",
    "GDK_PIXBUF_MODULE_FILE",
    "GI_TYPELIB_PATH",
    "GIO_MODULE_DIR",
    "GSETTINGS_SCHEMA_DIR",
];

/// Strip the AppImage's own paths so a system program runs as the system built it.
fn outside_the_appimage(command: &mut std::process::Command) -> &mut std::process::Command {
    for key in APPIMAGE_ENV {
        command.env_remove(key);
    }
    command.env_remove("XDG_DATA_DIRS");
    command
}

/// Windows' PDF renderer: the Edge that ships with the system, or Chrome.
///
/// Linux does not come through here: the app prints the plan with its own web
/// view, so no browser has to be installed and none is carried in the AppImage.
#[cfg(target_os = "windows")]
fn pdf_browser_candidates() -> Vec<std::path::PathBuf> {
    let mut candidates = Vec::new();
    // Program Files first: a per-user install is the least privileged place to
    // find an executable, so it is the last resort.
    for variable in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(variable) {
            let base = std::path::Path::new(&base);
            candidates.push(base.join("Microsoft/Edge/Application/msedge.exe"));
            candidates.push(base.join("Google/Chrome/Application/chrome.exe"));
        }
    }
    candidates
}

#[cfg(target_os = "windows")]
fn find_pdf_browser() -> Option<std::path::PathBuf> {
    pdf_browser_candidates()
        .into_iter()
        .find(|candidate| candidate.is_file())
}

/// `file:///…` with spaces escaped, for Windows paths as well as Unix ones.
fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.trim_start_matches('/');
    format!("file:///{}", path.replace(' ', "%20"))
}

fn write_katex_assets(app: &tauri::AppHandle, root: &Path) -> Result<(), String> {
    let resolver = app.asset_resolver();
    let katex_dir = root.join("vendor/katex");
    std::fs::create_dir_all(katex_dir.join("fonts"))
        .map_err(|error| format!("The PDF report assets could not be written: {error}"))?;
    for file in crate::dto::KATEX_FILES {
        let bare = format!("vendor/katex/{file}");
        let rooted = format!("/{bare}");
        if let Some(asset) = resolver.get(bare).or_else(|| resolver.get(rooted)) {
            std::fs::write(katex_dir.join(file), asset.bytes)
                .map_err(|error| format!("The PDF report assets could not be written: {error}"))?;
        }
    }
    Ok(())
}

/// What the report screen sends so the PDF's footer can be written on Linux,
/// where the app's own web view prints the pages and does not draw `@page`
/// margin boxes. Absent values fall back to the report's own defaults.
#[derive(Debug, Clone, Deserialize)]
pub struct PdfFooter {
    pub reference: Option<String>,
    pub center: Option<String>,
}

/// The footer a report is printed with: the plan reference, and the credit line
/// or the report's default.
fn printed_footer(footer: Option<&PdfFooter>) -> crate::pdf::Footer {
    let (reference, center) = crate::report::footer_texts(
        footer
            .and_then(|footer| footer.reference.as_deref())
            .unwrap_or(""),
        footer.and_then(|footer| footer.center.as_deref()),
    );
    crate::pdf::Footer { reference, center }
}

/// The last preview, kept so *Save as PDF* writes exactly the pages the
/// operator was looking at instead of printing them a second time.
struct CachedPreview {
    key: u64,
    bytes: Vec<u8>,
}

static PREVIEW_CACHE: Mutex<Option<CachedPreview>> = Mutex::new(None);
static PREVIEW_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
/// One print at a time: the GTK main thread drives every print through the same
/// web view, and a preview must not queue behind a stale one.
static PREVIEW_LOCK: Mutex<()> = Mutex::new(());

const SUPERSEDED: &str = "The preview was superseded by a newer change.";

/// A cheap, stable key for a report: its HTML and the footer it is printed with.
fn report_key(
    html: &str,
    footer: &crate::pdf::Footer,
    margins: crate::report::PageMargins,
) -> u64 {
    // FNV-1a, 64-bit: comparing the whole report would cost as much as the
    // render it is avoiding.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let margin_key = format!(
        "{:.2},{:.2},{:.2},{:.2}",
        margins.top, margins.right, margins.bottom, margins.left
    );
    for bytes in [
        html.as_bytes(),
        footer.reference.as_bytes(),
        footer.center.as_bytes(),
        margin_key.as_bytes(),
    ] {
        for byte in bytes {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

/// Whether a newer preview has been asked for since `generation` was taken. A
/// superseded request must neither print nor store: its pages are already out
/// of date by the time they would be ready.
fn superseded(generation: u64) -> bool {
    PREVIEW_GENERATION.load(std::sync::atomic::Ordering::Relaxed) != generation
}

fn cached_preview(key: u64) -> Option<Vec<u8>> {
    PREVIEW_CACHE
        .lock()
        .ok()
        .and_then(|cache| cache.as_ref().filter(|entry| entry.key == key).map(|entry| entry.bytes.clone()))
}

/// Render a report into memory, through the same print and footer as the
/// export. The workspace is removed on both paths.
fn render_plan_bytes(
    app: &tauri::AppHandle,
    html: &str,
    footer: &crate::pdf::Footer,
    margins: crate::report::PageMargins,
) -> Result<Vec<u8>, String> {
    let workspace = private_workspace()?;
    let path = workspace.join("plan.pdf");
    let rendered = render_pdf_into(app, html, &path, footer, margins);
    let bytes = match rendered {
        Ok(()) => std::fs::read(&path)
            .map_err(|error| format!("The preview could not be read back: {error}")),
        Err(error) => Err(error),
    };
    let _ = std::fs::remove_dir_all(&workspace);
    bytes
}

/// Render the report for the Summary preview. The UI shows these pages, and
/// *Save as PDF* writes these same bytes when the plan has not changed since.
#[tauri::command]
pub async fn preview_pdf(
    app: tauri::AppHandle,
    html: String,
    footer: Option<PdfFooter>,
    margins: Option<crate::report::PageMargins>,
) -> Result<tauri::ipc::Response, String> {
    let footer = printed_footer(footer.as_ref());
    let margins = margins.unwrap_or_default().clamped();
    let key = report_key(&html, &footer, margins);
    if let Some(bytes) = cached_preview(key) {
        return Ok(tauri::ipc::Response::new(bytes));
    }

    let generation = PREVIEW_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        let _guard = PREVIEW_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // A newer request arrived while this one waited: printing this report
        // now would waste a web view print and race the cache.
        if superseded(generation) {
            return Err(SUPERSEDED.to_string());
        }
        let bytes = render_plan_bytes(&app, &html, &footer, margins)?;
        if superseded(generation) {
            return Err(SUPERSEDED.to_string());
        }
        if let Ok(mut cache) = PREVIEW_CACHE.lock() {
            *cache = Some(CachedPreview { key, bytes: bytes.clone() });
        }
        Ok(bytes)
    })
    .await
    .map_err(|error| format!("The preview could not be rendered: {error}"))??;
    Ok(tauri::ipc::Response::new(bytes))
}

/// A leaf file name for the save dialog: a suggested path must not be able to
/// pre-target a folder.
fn report_file_name(suggested: &str) -> String {
    Path::new(suggested)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("lifting-plan.html")
        .to_string()
}

/// Consume the one path the picker (or the `--chart=` hook) handed out.
fn claim_grant(holder: &ChartHolder, path: &str) -> Result<(), String> {
    let mut grant = holder.grant.lock().expect("chart holder poisoned");
    // Only a match spends the grant: a wrong path must not disable the one the
    // operator was given.
    if grant.as_deref() == Some(path) {
        *grant = None;
        Ok(())
    } else {
        Err("Choose the workbook with the Load chart picker before importing it.".to_string())
    }
}

fn render_pdf(
    app: &tauri::AppHandle,
    html: &str,
    target: &Path,
    footer: &crate::pdf::Footer,
    margins: crate::report::PageMargins,
) -> Result<(), String> {
    // The pages are printed, and then footered, into a staging file beside the
    // target. Only a finished PDF ever reaches the path the operator chose, so a
    // failed footer cannot leave a plan without its reference and page numbers.
    sweep_stale_attempts(target);
    let staging = staged_path(target);
    let _ = std::fs::remove_file(&staging);
    let rendered = render_pdf_into(app, html, &staging, footer, margins);
    match rendered {
        Ok(()) => move_into_place(&staging, target, "PDF"),
        Err(error) => {
            let _ = std::fs::remove_file(&staging);
            Err(error)
        }
    }
}

fn render_pdf_into(
    app: &tauri::AppHandle,
    html: &str,
    target: &Path,
    footer: &crate::pdf::Footer,
    margins: crate::report::PageMargins,
) -> Result<(), String> {
    let temp = private_workspace()?;
    let html_path = temp.join("report.html");
    // The footer is stamped onto the finished pages on every platform, so the
    // engines are handed the report without its `@page` margin boxes: no engine
    // version can decide whether a plan carries its reference and page numbers.
    std::fs::write(&html_path, crate::report::print_html(html))
        .map_err(|error| format!("The PDF report could not be prepared: {error}"))?;
    write_katex_assets(app, &temp)?;

    // Linux prints with the app's own web view; Windows with the WebView2 the
    // app already runs on, falling back to Edge.
    #[cfg(not(target_os = "windows"))]
    let printed = crate::pdf_print::print_to_pdf(
        app,
        file_url(&html_path),
        target.to_path_buf(),
        margins,
    )
    .map(|()| target.to_path_buf());
    #[cfg(target_os = "windows")]
    let printed = print_on_windows(app, &html_path, &temp, target, margins);

    let _ = std::fs::remove_dir_all(&temp);
    let printed = printed?;

    // The footer is written into a file beside the print, never over it: an
    // engine can still hold what it has just written, and a stamp that fails
    // must not take the printed pages with it.
    let result = (|| -> Result<(), String> {
        check_pdf(&printed)?;
        let stamped = sibling_path(&printed, "stamped");
        let _ = std::fs::remove_file(&stamped);
        let outcome = crate::pdf::stamp_to(&printed, &stamped, footer, margins)
            .and_then(|()| check_pdf(&stamped))
            .and_then(|()| move_into_place(&stamped, target, "PDF"));
        if outcome.is_err() {
            let _ = std::fs::remove_file(&stamped);
        }
        outcome
    })();

    if printed != target {
        let _ = retry_io(|| std::fs::remove_file(&printed));
    }
    result
}

/// Windows: print with the app's own WebView2, falling back to Edge. Returns the
/// verified PDF that one of them wrote.
#[cfg(target_os = "windows")]
fn print_on_windows(
    app: &tauri::AppHandle,
    html_path: &Path,
    temp: &Path,
    target: &Path,
    margins: crate::report::PageMargins,
) -> Result<std::path::PathBuf, String> {
    // Beside the target, not in the temp workspace: Windows cannot rename across
    // volumes, and the operator's folder is often on another drive.
    let in_app = sibling_path(target, "webview2");
    let via_edge = sibling_path(target, "edge");
    let _ = std::fs::remove_file(&in_app);
    let _ = std::fs::remove_file(&via_edge);

    // Headless Edge first: it prints without a window, so the page view's
    // refresh cannot flash a white print window over the app. Windows always
    // carries Edge; the app's own WebView2 printer stays as the fallback for a
    // machine where it has been removed.
    match render_with_browser(html_path, temp, &via_edge)
        .and_then(|()| check_pdf(&via_edge))
    {
        Ok(()) => Ok(via_edge),
        Err(first) => {
            let _ = std::fs::remove_file(&via_edge);
            let in_app_result = crate::pdf_windows::print_to_pdf(app, html_path, &in_app, margins)
                .and_then(|()| check_pdf(&in_app));
            match in_app_result {
                Ok(()) => Ok(in_app),
                Err(second) => {
                    let _ = std::fs::remove_file(&in_app);
                    Err(format!(
                        "Edge could not print the plan ({first}); the app's own printer \
                         failed too ({second})."
                    ))
                }
            }
        }
    }
}

/// A fresh workspace nobody else can read or guess: the report's HTML and KaTeX
/// assets are written there before printing, and they carry the plan's data.
fn private_workspace() -> Result<std::path::PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp = std::env::temp_dir().join(format!(
        "lifting-plan-pdf-{}-{stamp}",
        std::process::id()
    ));
    // The mode is a Unix-only call, so the binding is only `mut` there; the
    // Windows compiler would otherwise warn that the mutability is unused.
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    };
    #[cfg(not(unix))]
    let builder = std::fs::DirBuilder::new();
    builder
        .create(&temp)
        .map_err(|error| format!("The PDF workspace could not be created: {error}"))?;
    Ok(temp)
}

/// One print attempt's file, beside the target so the move into place is a
/// rename on the same volume.
fn sibling_path(target: &Path, attempt: &str) -> std::path::PathBuf {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "lifting-plan.pdf".to_string());
    target.with_file_name(format!(".{name}.{attempt}-{}", std::process::id()))
}

/// Where the PDF is written before it is known to be complete.
fn staged_path(target: &Path) -> std::path::PathBuf {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "lifting-plan.pdf".to_string());
    target.with_file_name(format!(".{name}.lpc-part-{}", std::process::id()))
}

/// Write finished PDF bytes to the path the operator chose, through the same
/// staging file as a render, so a failure never leaves a partial plan.
fn write_bytes(bytes: &[u8], target: &Path, what: &str) -> Result<(), String> {
    sweep_stale_attempts(target);
    let staging = staged_path(target);
    std::fs::write(&staging, bytes).map_err(|error| {
        let _ = std::fs::remove_file(&staging);
        format!("The {what} could not be written to that folder: {error}")
    })?;
    move_into_place(&staging, target, what)
}

/// Retry a file operation a few times: on Windows a just-written PDF can be
/// held for a moment by the engine, an indexer or a virus scanner, and the next
/// attempt usually succeeds.
fn retry_io<T>(mut operation: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    #[cfg(not(target_os = "windows"))]
    {
        operation()
    }
    #[cfg(target_os = "windows")]
    {
        // Only a file that another process is momentarily holding can succeed on
        // a retry. A read-only target, a full disk or a refused account cannot,
        // and must say so at once instead of after a second of sleeping.
        const SHARING_VIOLATION: i32 = 32;
        const LOCK_VIOLATION: i32 = 33;
        let mut attempt = 0u32;
        loop {
            match operation() {
                Ok(value) => return Ok(value),
                Err(error) => {
                    let transient = matches!(
                        error.raw_os_error(),
                        Some(SHARING_VIOLATION) | Some(LOCK_VIOLATION)
                    );
                    if !transient || attempt == 4 {
                        return Err(error);
                    }
                    std::thread::sleep(Duration::from_millis(50u64 << attempt));
                    attempt += 1;
                }
            }
        }
    }
}

/// Remove leftovers from an earlier save that was interrupted: they sit beside
/// the operator's file, and a crash mid-print can leave one behind. Only files
/// named after this exact target, and only if they are old, so a save happening
/// right now (in another window or process) is never touched.
fn sweep_stale_attempts(target: &Path) {
    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
        return;
    };
    let prefix = format!(".{}.lpc-part-", name.to_string_lossy());
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let stale = std::time::Duration::from_secs(60 * 60);
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.starts_with(&prefix) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .map(|age| age > stale)
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Move the finished PDF to the path the operator chose. On both platforms a
/// rename replaces an existing file in one step, so the previous plan is never
/// deleted before the new one is ready.
fn move_into_place(staging: &Path, target: &Path, what: &str) -> Result<(), String> {
    if !staging.is_file() {
        return Err(format!(
            "The {what} was not written, so the chosen file was left as it was."
        ));
    }
    match retry_io(|| std::fs::rename(staging, target)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(staging);
            let reason = match error.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "the file or its folder is read-only, or this account cannot write there"
                }
                _ => "another program may still have the file open",
            };
            Err(format!(
                "The {what} could not be saved as {}: {reason} ({error}).",
                target.display()
            ))
        }
    }
}

/// Reject a print that wrote nothing, or something that is not a PDF.
fn check_pdf(target: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(target)
        .map_err(|error| format!("The PDF was not written: {error}"))?;
    let mut header = [0u8; 5];
    file.read_exact(&mut header)
        .map_err(|_| "The PDF renderer wrote an empty file.".to_string())?;
    if &header != b"%PDF-" {
        let _ = std::fs::remove_file(target);
        return Err("The PDF renderer did not produce a PDF. The report was not saved.".to_string());
    }
    Ok(())
}

/// Windows: print with the Edge the system already carries.
#[cfg(target_os = "windows")]
fn render_with_browser(
    html_path: &Path,
    temp: &Path,
    target: &Path,
) -> Result<(), String> {
    let browser = find_pdf_browser().ok_or_else(|| {
        "No PDF renderer was found. Microsoft Edge is part of Windows 10 and 11; \
         if it has been removed, reinstall it to save plans as PDF."
            .to_string()
    })?;
    let profile = temp.join("profile");
    std::fs::create_dir_all(&profile)
        .map_err(|error| format!("The PDF workspace could not be created: {error}"))?;

    let mut child = outside_the_appimage(&mut std::process::Command::new(&browser))
        .arg("--headless")
        .arg("--disable-gpu")
        .arg("--no-pdf-header-footer")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--print-to-pdf={}", target.display()))
        .arg(file_url(html_path))
        .spawn()
        .map_err(|error| format!("The PDF renderer could not start: {error}"))?;

    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(target);
                return Err("The PDF renderer did not finish within 90 seconds.".to_string());
            }
            Err(error) => {
                let _ = std::fs::remove_file(target);
                return Err(format!("The PDF renderer could not be followed: {error}"));
            }
        }
    };

    if !status.success() {
        let _ = std::fs::remove_file(target);
        return Err(format!(
            "The PDF renderer exited with {status}. The report was not saved."
        ));
    }
    Ok(())
}

/// Write the report as a PDF with the report's own 1-inch page margin.
#[tauri::command]
pub async fn save_pdf(
    app: tauri::AppHandle,
    html: String,
    suggested_name: String,
    footer: Option<PdfFooter>,
    margins: Option<crate::report::PageMargins>,
) -> Result<Option<String>, String> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Save lifting plan as PDF")
        .set_file_name(&suggested_name)
        .add_filter("PDF document", &["pdf"])
        .save_file()
        .await;
    let Some(handle) = handle else {
        return Ok(None);
    };
    let mut target = handle.path().to_path_buf();
    if !target
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
    {
        target.set_extension("pdf");
    }

    let footer = printed_footer(footer.as_ref());
    let margins = margins.unwrap_or_default().clamped();
    let key = report_key(&html, &footer, margins);
    let cached = cached_preview(key);

    let target_for_render = target.clone();
    tauri::async_runtime::spawn_blocking(move || match cached {
        // The operator is saving what the preview showed: write those bytes,
        // so the file cannot differ from the pages on screen.
        Some(bytes) => write_bytes(&bytes, &target_for_render, "PDF"),
        // One print at a time, so saving and previewing cannot fight over the
        // GTK main thread.
        None => {
            let _guard = PREVIEW_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            render_pdf(&app, &html, &target_for_render, &footer, margins)
        }
    })
    .await
    .map_err(|error| format!("The PDF export failed: {error}"))??;
    Ok(Some(target.to_string_lossy().to_string()))
}

/// Render a one-page probe report through the real export path and check the
/// result. This is the hook the Windows CI job runs: it proves that the PDF
/// export works on the platform, which a compile check cannot.
pub fn export_probe(app: &tauri::AppHandle, target: &Path) -> Result<(), String> {
    let dir = target
        .parent()
        .ok_or_else(|| "The probe needs a folder to write into.".to_string())?;
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "probe.pdf".to_string());

    // The shapes a real save has to survive: a new file, replacing one that is
    // already there, a folder with spaces and non-ASCII in its name, and nested
    // folders the dialog can hand back.
    let spaced = dir.join("probe folder").join(format!("Ünicode {name}"));
    let nested = dir.join("probe").join("nested").join("deeper").join(&name);
    for (index, path) in [
        target.to_path_buf(),
        target.to_path_buf(),
        spaced,
        nested,
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("The probe folder could not be created: {error}"))?;
        }
        probe_one(app, &path)
            .map_err(|error| format!("Save location {} failed: {error}", index + 1))?;
    }
    probe_refusals(app, target)?;
    // The probe leaves nothing behind beside the operator's own file.
    let _ = std::fs::remove_dir_all(dir.join("probe folder"));
    let _ = std::fs::remove_dir_all(dir.join("probe"));
    Ok(())
}

/// A save that must be refused: the operator's previous plan has to survive it.
fn probe_refusals(app: &tauri::AppHandle, target: &Path) -> Result<(), String> {
    // A PDF that is open in another program: Windows will not replace a file
    // whose handle was opened without sharing. This is the case the retry and
    // the message exist for.
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Read the existing plan before holding the file: while the handle is
        // open without sharing, nothing else can read it either.
        let before = std::fs::read(target).unwrap_or_default();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(target)
            .map_err(|error| format!("The probe could not hold its own file: {error}"))?;
        let outcome = probe_one(app, target);
        drop(held);
        let after = std::fs::read(target).unwrap_or_default();
        if outcome.is_ok() {
            return Err("A PDF held by another program was replaced anyway.".to_string());
        }
        if before != after {
            return Err("A failed save changed the plan that was already there.".to_string());
        }
    }
    // A folder this account cannot write to, holding a plan that must survive.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = target.parent().unwrap_or(target).join("probe read-only");
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("The probe folder could not be created: {error}"))?;
        let path = folder.join("plan.pdf");
        std::fs::write(&path, b"previous plan")
            .map_err(|error| format!("The probe plan could not be written: {error}"))?;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500))
            .map_err(|error| format!("The probe folder could not be made read-only: {error}"))?;

        // A privileged account can write anywhere, so the case proves nothing
        // there: it is skipped rather than failed.
        let verdict = if std::fs::write(folder.join("probe-writable"), b"x").is_ok() {
            let _ = std::fs::remove_file(folder.join("probe-writable"));
            Ok(())
        } else {
            let outcome = probe_one(app, &path);
            let after = std::fs::read(&path).unwrap_or_default();
            match outcome {
                Ok(()) => Err("A read-only folder accepted a PDF.".to_string()),
                Err(_) if after != b"previous plan" => {
                    Err("A refused save changed the plan that was already there.".to_string())
                }
                Err(_) => Ok(()),
            }
        };

        let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&folder);
        verdict?;
    }
    let _ = app;
    Ok(())
}

fn probe_one(app: &tauri::AppHandle, target: &Path) -> Result<(), String> {
    let footer = crate::pdf::Footer {
        reference: "PROBE-0001".to_string(),
        center: crate::report::DEFAULT_FOOTER.to_string(),
    };
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">{}</head>\
         <body><div class=\"report\"><h1>Export probe</h1>\
         <p>PROBE-MARKER</p></div></body></html>",
        crate::report::REPORT_CSS
    );
    render_pdf(
        app,
        &html,
        target,
        &footer,
        crate::report::PageMargins::default(),
    )?;
    check_pdf(target)?;

    // The footer must be on the page, and the page must be a real one.
    let bytes = std::fs::read(target)
        .map_err(|error| format!("The probe PDF could not be read: {error}"))?;
    if !bytes.windows(9).any(|window| window == b"LPCFooter") {
        return Err("The probe PDF has no footer drawn on it.".to_string());
    }
    let document = lopdf::Document::load(target)
        .map_err(|error| format!("The probe PDF could not be parsed: {error}"))?;
    if document.get_pages().is_empty() {
        return Err("The probe PDF has no pages.".to_string());
    }
    Ok(())
}

/// Open a path or URL with the platform's own opener.
///
/// Windows uses `ShellExecuteW` rather than `cmd /C start`, so the target is
/// data: a file name or URL containing `&`, `|` or `%` cannot become a second
/// command. `cmd` was the old path, and Rust's argument quoting follows the C
/// runtime's rules, not cmd's.
pub fn open_with_desktop(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::core::{w, HSTRING};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let file = HSTRING::from(target);
        // SAFETY: the strings outlive the call, and `open` is a fixed verb.
        let result = unsafe { ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL) };
        // ShellExecuteW reports success as a value greater than 32.
        if result.0 as isize > 32 {
            return Ok(());
        }
        return Err("No application could open that.".to_string());
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(target);
        outside_the_appimage(&mut command)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("No application could open that: {error}"))
    }
}

/// Open a saved report in the desktop's own browser.
#[tauri::command]
pub fn open_report_file(path: String) -> Result<(), String> {
    open_with_desktop(&path)
}

#[allow(dead_code)]
fn ensure_nonuniform_variant_marker(result: &NonuniformResult) -> &'static str {
    match result {
        NonuniformResult::Asym(_) => "asym",
        NonuniformResult::Tandem(_) => "tandem",
    }
}

#[cfg(test)]
mod pdf_export_tests {
    use super::*;

    #[test]
    fn a_scheme_name_maps_to_the_native_window_theme() {
        assert_eq!(window_theme("light"), Some(tauri::Theme::Light));
        assert_eq!(window_theme("dark"), Some(tauri::Theme::Dark));
        assert_eq!(window_theme("system"), None);
        assert_eq!(window_theme("midnight"), None);
    }

    #[test]
    fn file_urls_escape_spaces_and_use_forward_slashes() {
        assert_eq!(
            file_url(Path::new("/tmp/a b.html")),
            "file:///tmp/a%20b.html"
        );
        assert_eq!(
            file_url(Path::new("C:\\Users\\A B\\report.html")),
            "file:///C:/Users/A%20B/report.html"
        );
    }

    #[test]
    fn an_external_program_is_started_outside_the_appimage() {
        let mut command = std::process::Command::new("true");
        command.env("LD_LIBRARY_PATH", "/tmp/appimage/usr/lib");
        command.env_remove("APPDIR");
        outside_the_appimage(&mut command);
        let removed: Vec<String> = command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(key, _)| key.to_string_lossy().to_string())
            .collect();
        for key in ["LD_LIBRARY_PATH", "APPDIR", "GTK_PATH", "XDG_DATA_DIRS"] {
            assert!(removed.contains(&key.to_string()), "kept {key}");
        }
    }

    #[test]
    fn a_suggested_report_name_cannot_choose_a_folder() {
        assert_eq!(report_file_name("lifting-plan.html"), "lifting-plan.html");
        assert_eq!(report_file_name("/etc/passwd"), "passwd");
        assert_eq!(report_file_name("../../autostart/x.desktop"), "x.desktop");
        assert_eq!(report_file_name(".."), "lifting-plan.html");
        assert_eq!(report_file_name(""), "lifting-plan.html");
    }

    #[test]
    fn a_workbook_can_only_be_imported_from_the_granted_path() {
        let holder = ChartHolder::new();
        assert!(claim_grant(&holder, "/etc/passwd").is_err(), "no grant yet");
        *holder.grant.lock().unwrap() = Some("/tmp/chart.xlsx".to_string());
        assert!(claim_grant(&holder, "/etc/passwd").is_err(), "another path");
        assert!(claim_grant(&holder, "/tmp/chart.xlsx").is_ok());
        assert!(claim_grant(&holder, "/tmp/chart.xlsx").is_err(), "the grant is spent");
    }

    #[test]
    fn a_finished_pdf_replaces_the_chosen_file() {
        let dir = std::env::temp_dir().join(format!("lpc-staging-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("plan.pdf");
        let staging = staged_path(&target);
        // The staging file is a sibling, so the move is a rename, not a copy
        // across filesystems — and it is hidden and unique to the process.
        assert_eq!(staging.parent(), target.parent());
        assert!(staging
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(&format!(".plan.pdf.lpc-part-{}", std::process::id())));

        std::fs::write(&target, b"previous plan").unwrap();
        std::fs::write(&staging, b"new plan").unwrap();
        move_into_place(&staging, &target, "PDF").unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"new plan");
        assert!(!staging.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_export_leaves_the_chosen_file_alone() {
        // The footer is written after printing; if that step fails the operator
        // keeps the plan they had, rather than an unfootered replacement.
        let dir = std::env::temp_dir().join(format!("lpc-staging-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("plan.pdf");
        std::fs::write(&target, b"previous plan").unwrap();

        let error = move_into_place(&staged_path(&target), &target, "PDF")
            .expect_err("a missing staging file must not replace the target");
        assert!(error.contains("left as it was"), "{error}");
        assert_eq!(std::fs::read(&target).unwrap(), b"previous plan");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_newer_preview_supersedes_an_older_one() {
        // The generation gate is what stops a superseded request from printing
        // or storing. Only this test touches the counter, so it can drive it.
        let mine = PREVIEW_GENERATION
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        assert!(!superseded(mine));
        PREVIEW_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(superseded(mine), "a newer request must supersede this one");
    }

    #[test]
    fn an_interrupted_save_is_cleared_but_a_fresh_one_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("lpc-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("plan.pdf");
        let stale = dir.join(".plan.pdf.lpc-part-999");
        let unrelated = dir.join(".other.pdf.lpc-part-999");
        std::fs::write(&stale, b"leftover").unwrap();
        std::fs::write(&unrelated, b"not ours").unwrap();
        // Age the leftover beyond the hour the sweep waits for.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60);
        let file = std::fs::File::options().write(true).open(&stale).unwrap();
        file.set_modified(old).unwrap();

        sweep_stale_attempts(&target);
        assert!(!stale.exists(), "an old leftover for this plan is removed");
        assert!(unrelated.exists(), "another plan's file is never touched");

        let recent = dir.join(".plan.pdf.lpc-part-1000");
        std::fs::write(&recent, b"in flight").unwrap();
        // A user file that merely starts with the plan's name is not ours.
        let user = dir.join(".plan.pdf.notes");
        std::fs::write(&user, b"mine").unwrap();
        let file = std::fs::File::options().write(true).open(&user).unwrap();
        file.set_modified(old).unwrap();

        sweep_stale_attempts(&target);
        assert!(recent.exists(), "a save happening now is left alone");
        assert!(user.exists(), "a user file with a similar name is left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_report_key_changes_with_the_report_and_its_footer() {
        let footer = crate::pdf::Footer {
            reference: "LP-1".to_string(),
            center: "Credit".to_string(),
        };
        let base = report_key(
            "<p>plan</p>",
            &footer,
            crate::report::PageMargins::default(),
        );
        assert_eq!(
            base,
            report_key("<p>plan</p>", &footer, crate::report::PageMargins::default())
        );

        let other_footer = crate::pdf::Footer {
            reference: "LP-2".to_string(),
            center: "Credit".to_string(),
        };
        assert_ne!(
            base,
            report_key(
                "<p>plan</p>",
                &other_footer,
                crate::report::PageMargins::default()
            )
        );
        assert_ne!(
            base,
            report_key("<p>plan 2</p>", &footer, crate::report::PageMargins::default())
        );
        // A credit-line edit is a different printed footer, so a different key.
        let other_credit = crate::pdf::Footer {
            reference: "LP-1".to_string(),
            center: "Someone else".to_string(),
        };
        assert_ne!(
            base,
            report_key(
                "<p>plan</p>",
                &other_credit,
                crate::report::PageMargins::default()
            )
        );
    }

    #[test]
    fn finishing_a_pdf_from_memory_replaces_the_file_in_one_step() {
        let dir = std::env::temp_dir().join(format!("lpc-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("plan.pdf");
        std::fs::write(&target, b"old").unwrap();

        write_bytes(b"%PDF-1.7 preview", &target, "PDF").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"%PDF-1.7 preview");
        // Nothing is left beside it.
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".part-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pdf_footer_matches_the_report_defaults() {
        // The PDF export writes the footer onto the pages on Linux, so it has
        // to resolve exactly as the report's own margin boxes do.
        let (reference, center) = crate::report::footer_texts("", None);
        assert_eq!(reference, "No reference");
        assert_eq!(center, crate::report::DEFAULT_FOOTER);

        let (reference, center) =
            crate::report::footer_texts("  LP-2026-014  ", Some("Checked by A. Rigger"));
        assert_eq!(reference, "LP-2026-014");
        assert_eq!(center, "Checked by A. Rigger");
    }
}

#[cfg(test)]
mod tests {
    use super::ChartAction;

    #[test]
    fn a_resafety_action_needs_both_rules_and_a_number() {
        let ok: ChartAction = serde_json::from_str(
            r#"{"action":"resafety","safety":"telescopic_1_25","previous":"chart_75","gross":0}"#,
        )
        .unwrap();
        assert!(matches!(
            ok,
            ChartAction::Resafety {
                gross: 0.0,
                ..
            }
        ));
        // No rule to compare against: refused rather than guessed.
        assert!(serde_json::from_str::<ChartAction>(
            r#"{"action":"resafety","safety":"chart_75"}"#
        )
        .is_err());
        // Only the three named rules exist.
        assert!(serde_json::from_str::<ChartAction>(
            r#"{"action":"resafety","safety":"chart_75","previous":"nope"}"#
        )
        .is_err());
    }
}
