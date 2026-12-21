// Summary: the printable calculation report, typeset with the bundled KaTeX.

import { el, svgIcon, debounce, escapeHtml } from "../dom.js";
import { api, errorText } from "../api.js";
import { card, field, numberInput, textInput, withUnit } from "../components.js";
import {
  applyDiagramState,
  captureDiagramState,
  captureWorkingDiagram,
} from "../graph/snapshot.js";
import { createPdfViewer } from "../pdf-viewer.js";
import { pageFirstBox } from "../pdf-math.js";
import { withTimeout } from "../async.js";
import { buildReportKey, createSingleFlight, ensureQuality } from "../report-build.js";
import { DIAGRAM_SCALE_DEFAULT } from "../graph/diagram-scale.js";

export function createReportScreen(ctx) {
  const { store, catalog, toast } = ctx;

  // A new plan starts with the crane check alone: that is the section every plan
  // needs. The rest are opt-in, so nothing unticked can look like an omission.
  const sections = {
    plan: true,
    crane: true,
    lines: true,
    outrigger: true,
    uniform: false,
    nonuniform: false,
    tandem: false,
  };
  let lastHtml = "";
  let lastKey = "";
  let lastQuality = "";
  let lastSavedPath = null;
  let lastSavedHtml = "";
  const DEFAULT_FOOTER =
    "Prepared with Lifting Plan Calculator by Zhafri Syazwi — zhafribs@gmail.com";
  let footerText = DEFAULT_FOOTER;
  // The issue stamp belongs to the session, not to each keystroke.
  const now = new Date();
  let issuedAt = [
    String(now.getDate()).padStart(2, "0"),
    String(now.getMonth() + 1).padStart(2, "0"),
    now.getFullYear(),
  ].join("-");
  const issuedFoot = el("span", { class: "faint", text: `Issued ${issuedAt} — kept with the plan.` });
  // Sign-off lines live here, not in the lift state: they are printed on the
  // plan and never reach the engine.
  const signoff = {
    reference: "",
    prepared_by: "",
    operated_by: "",
    checked_by: "",
    approved_by: "",
  };
  const signoffInputs = {};
  let footerInput = null;

  const planFields = [
    ["reference", "Plan reference"],
    ["prepared_by", "Prepared by"],
    ["operated_by", "Operated by"],
    ["checked_by", "Checked by"],
    ["approved_by", "Approved by"],
  ];

  // One sling arrangement per plan: the three sling sections replace each other.
  const EXCLUSIVE = ["uniform", "nonuniform", "tandem"];
  const checkBoxes = {};
  // Sections the operator has pushed to a new page. Empty by default: the
  // report finds its own breaks until someone asks for a specific layout.
  const pageBreaks = new Set();
  const breakBoxes = {};
  const checkNodes = {
    plan: ["Plan details", "The plan reference in the heading and the sign-off lines"],
    crane: ["Crane", "Capacity check against the load chart"],
    lines: ["Load Items and Lifting Tackle", "The lines that make up the lift"],
    outrigger: ["Outrigger Pad Size", "Bearing area from the BS 8004 ground table"],
    uniform: ["Uniform Load", "The selected sling arrangement"],
    nonuniform: ["Nonuniform Load", "The asymmetric bridle"],
    tandem: ["Tandem", "The two-crane lift"],
  };
  for (const [key, [title, desc]] of Object.entries(checkNodes)) {
    const input = el("input", { type: "checkbox" });
    input.checked = sections[key];
    input.addEventListener("change", () => {
      sections[key] = input.checked;
      breakBoxes[key].disabled = !input.checked;
      if (!input.checked) {
        // A page break on a hidden section is a state Save refuses.
        breakBoxes[key].checked = false;
        pageBreaks.delete(key);
      }
      if (input.checked && EXCLUSIVE.includes(key)) {
        for (const other of EXCLUSIVE) {
          if (other === key) continue;
          sections[other] = false;
          checkBoxes[other].checked = false;
          breakBoxes[other].checked = false;
          breakBoxes[other].disabled = true;
          pageBreaks.delete(other);
        }
      }
      schedulePreview(0);
      schedulePdf(0);
    });
    checkBoxes[key] = input;

    const breakInput = el("input", { type: "checkbox" });
    breakInput.title = "Start this section on a new page";
    breakInput.disabled = !sections[key];
    breakInput.addEventListener("change", () => {
      if (breakInput.checked) pageBreaks.add(key);
      else pageBreaks.delete(key);
      schedulePreview(0);
      schedulePdf(0);
    });
    breakBoxes[key] = breakInput;
  }

  const diagramInput = el("input", { type: "checkbox" });
  diagramInput.checked = true;
  let diagramScale = DIAGRAM_SCALE_DEFAULT;
  const diagramScaleInput = numberInput({
    value: DIAGRAM_SCALE_DEFAULT,
    onInput: (value) => {
      const parsed = Number(value);
      if (Number.isFinite(parsed) && parsed > 0) {
        diagramScale = Math.min(100, Math.max(25, parsed));
        schedulePreview(0);
        schedulePdf(0);
      }
    },
  });
  diagramScaleInput.classList.add("diagram-scale-input");
  diagramScaleInput.disabled = false;
  // A typed figure is normalised once focus leaves, so the field shows the
  // value the report actually used.
  diagramScaleInput.addEventListener("blur", () => {
    const parsed = Number(diagramScaleInput.value);
    const next = Number.isFinite(parsed)
      ? Math.min(100, Math.max(25, parsed))
      : DIAGRAM_SCALE_DEFAULT;
    diagramScaleInput.value = String(next);
    diagramScale = next;
    schedulePreview(0);
    schedulePdf(0);
  });
  diagramInput.addEventListener("change", () => {
    diagramScaleInput.disabled = !diagramInput.checked;
    if (!diagramInput.checked) {
      schedulePreview(0);
      schedulePdf(0);
      return;
    }
    const url = captureWorkingDiagram({
      scale: previewMode === "pages" ? 3 : 2,
      format: "svg",
      diagramScale,
    });
    if (!url) {
      diagramInput.checked = false;
      diagramScaleInput.disabled = true;
      toast(
        "The working range diagram could not be drawn; check the Graph tab inputs.",
        "error",
      );
      return;
    }
    schedulePreview(0);
    schedulePdf(0);
  });
  const diagramRow = el(
    "label",
    { class: "check" },
    diagramInput,
    el(
      "span",
      {},
      el("div", { class: "t", text: "Working Range Diagram" }),
      el("div", { class: "d", text: "The current crane and jib configuration" }),
    ),
    el(
      "span",
      { class: "diagram-scale" },
      el("span", { class: "d", text: "Scale" }),
      withUnit(diagramScaleInput, "%"),
    ),
  );

  // The preview runs under the app's Content-Security-Policy: scripts only from
  // the app's own origin, no inline script and no inline handler. A `sandbox`
  // attribute was tried and rejected: an opaque origin makes `script-src 'self'`
  // match nothing, so the report's own KaTeX pass would not run.
  const frame = el("iframe", { "aria-label": "Report preview" });
  const frameWrap = el("div", { class: "report-frame" }, frame);
  // The page-first box while the PDF prints; null when no preview is showing.
  let pageFirst = null;

  // The frame reports its KaTeX pass by message: an opaque-origin document
  // cannot be read from here.
  window.addEventListener("message", (event) => {
    const data = event.data;
    if (!data || (data.lpcReport !== "ready" && data.lpcReport !== "error")) return;
    window.uilog &&
      window.uilog(
        data.lpcReport === "error"
          ? `report katex error: ${data.error}`
          : `report preview ready: ${data.equations} typeset equations`,
      );
  });

  // The page view: the report as the PDF that will be saved, so the operator
  // sees the real page breaks and can zoom into a figure. It is rendered on
  // demand — opening the view, a section change, or leaving a field — never on
  // every keystroke, because each render is a full print.
  let previewMode = "pages";
  let pdfBusy = false;
  let lastPdfHtml = "";
  let pdfStale = false;

  const pdfPageLabel = el("span", { class: "faint pdf-page-label", text: "No pages" });
  const pdfStatus = el("span", { class: "faint pdf-status" });
  const viewer = createPdfViewer({
    onChange: ({ pages, label, zoom, busy }) => {
      // While the first page stands in, the viewer has no document yet; its
      // "No pages" would contradict the page on screen.
      pdfPageLabel.textContent = pageFirst && pages === 0 ? "Page 1" : label;
      pdfStatus.textContent = busy || pdfBusy ? "Rendering…" : "";
      zoomLabel.textContent = `${Math.round(zoom * 100)}%`;
      for (const control of zoomControls) control.disabled = pages === 0;
    },
  });
  const pdfSkeleton = el(
    "div",
    { class: "pdf-skeleton", "aria-hidden": "true" },
    el(
      "div",
      { class: "pdf-skeleton-card" },
      el("div", { class: "pdf-skeleton-page" }),
      el("span", { text: "Preparing page 1\u2026" }),
    ),
  );
  pdfSkeleton.hidden = true;
  const pdfWrap = el("div", { class: "report-pdf" }, viewer.element, pdfSkeleton);

  const zoomLabel = el("span", { class: "zoom-label", text: "100%" });
  const zoomControls = [];
  function zoomButton(label, title, onClick) {
    // A glyph label needs a name; a word label already is one, and overriding it
    // would stop "click Fit width" from working.
    const button = el("button", {
      class: "btn small",
      title,
      ...(label === "\u2212" || label === "+" ? { "aria-label": title } : {}),
      onClick,
    });
    button.textContent = label;
    zoomControls.push(button);
    return button;
  }
  const zoomOut = zoomButton("\u2212", "Zoom out", () => viewer.zoomBy(-1));
  const zoomIn = zoomButton("+", "Zoom in", () => viewer.zoomBy(1));
  const fitButton = zoomButton("Fit width", "Fit the page to the pane", () => viewer.setFit("width"));
  const refreshButton = zoomButton("Refresh", "Redraw from the current inputs", () => {
    if (previewMode === "pages") refreshPdf({ force: true });
  });
  // Native pinch and Ctrl+wheel mean zoom, not browser zoom.
  viewer.element.addEventListener(
    "wheel",
    (event) => {
      if (!event.ctrlKey) return;
      event.preventDefault();
      viewer.zoomBy(event.deltaY > 0 ? -1 : 1);
    },
    { passive: false },
  );

  const modeButtons = {};
  function previewButton(mode, label, title) {
    const button = el("button", { class: "seg", title, onClick: () => setPreviewMode(mode) });
    button.textContent = label;
    modeButtons[mode] = button;
    return button;
  }
  const pagesButton = previewButton("pages", "Pages", "The report as the PDF that will be saved");
  const liveButton = previewButton("live", "Live", "The report as it is being typed");

  // --- Page margins -------------------------------------------------------
  // Millimetres, session-only like the plan itself: the print, the footer and
  // the exported HTML all take these four numbers, so the page cannot be
  // printed with one margin and labelled with another.
  let margins = { top: 25.4, right: 25.4, bottom: 25.4, left: 25.4 };
  const MARGIN_MIN = 5;
  const MARGIN_MAX = 50;
  const marginInputs = {};
  const marginHint = el("span", { class: "margin-hint" });
  const marginError = el("p", { class: "margin-error", role: "alert", hidden: true });

  const marginSides = [
    ["top", "Top"],
    ["right", "Right"],
    ["bottom", "Bottom"],
    ["left", "Left"],
  ];
  const marginGrid = el(
    "div",
    { class: "margin-grid" },
    ...marginSides.map(([key, label]) => {
      const input = el("input", {
        class: "num",
        type: "number",
        min: String(MARGIN_MIN),
        max: String(MARGIN_MAX),
        step: "1",
        value: String(margins[key]),
      });
      input.addEventListener("input", updateMarginHint);
      marginInputs[key] = input;
      return field({ label, unit: "mm", input });
    }),
  );
  const applyMargins = el(
    "button",
    { class: "btn primary small", onClick: () => applyPageMargins() },
    "Apply",
  );
  function presetMargins(mm) {
    for (const [key] of marginSides) marginInputs[key].value = String(mm);
    updateMarginHint();
  }
  const marginPanel = el(
    "div",
    {
      class: "margin-panel",
      role: "dialog",
      "aria-label": "Page margins",
      hidden: true,
    },
    el("h4", { text: "Page margins" }),
    marginGrid,
    el(
      "div",
      { class: "margin-presets" },
      el("button", { class: "btn small", onClick: () => presetMargins(25.4) }, "1 inch"),
      el("button", { class: "btn small", onClick: () => presetMargins(20) }, "20 mm"),
      el("button", { class: "btn small", onClick: () => presetMargins(12.7) }, "0.5 inch"),
      el("button", { class: "btn small", onClick: () => presetMargins(10) }, "10 mm"),
    ),
    marginHint,
    marginError,
    el(
      "div",
      { class: "margin-actions" },
      el("button", { class: "btn small", onClick: () => closeMargins() }, "Cancel"),
      applyMargins,
    ),
  );
  const marginButton = el(
    "button",
    {
      class: "btn small",
      title: "The printed page's margins, in millimetres",
      "aria-haspopup": "dialog",
      "aria-expanded": "false",
      onClick: () => toggleMargins(),
    },
    "Margins",
  );
  const marginControl = el("div", { class: "margin-control" }, marginButton, marginPanel);

  function readMargins() {
    const next = {};
    for (const [key] of marginSides) next[key] = Number(marginInputs[key].value);
    return next;
  }

  /** Why these four numbers cannot be printed, or "" when they can. */
  function marginProblem(next) {
    for (const [key, label] of marginSides) {
      const value = next[key];
      if (!Number.isFinite(value)) return `Enter a number for ${label.toLowerCase()}.`;
      if (value < MARGIN_MIN || value > MARGIN_MAX) {
        return `Each margin must be between ${MARGIN_MIN} and ${MARGIN_MAX} mm.`;
      }
    }
    const width = 210 - next.left - next.right;
    const height = 297 - next.top - next.bottom;
    if (width < 60 || height < 60) {
      return "That leaves too little of the sheet. Keep at least 60 mm of text width and height.";
    }
    return "";
  }

  function updateMarginHint() {
    const next = readMargins();
    const problem = marginProblem(next);
    const width = Math.max(0, 210 - next.left - next.right);
    const height = Math.max(0, 297 - next.top - next.bottom);
    marginHint.textContent = `Text area: ${width.toFixed(0)} × ${height.toFixed(0)} mm on A4`;
    marginError.textContent = problem;
    marginError.hidden = problem === "";
    applyMargins.disabled = problem !== "";
  }

  function toggleMargins() {
    if (marginPanel.hidden) {
      for (const [key] of marginSides) marginInputs[key].value = String(margins[key]);
      updateMarginHint();
      marginPanel.hidden = false;
      marginButton.setAttribute("aria-expanded", "true");
      marginInputs.top.focus();
      marginInputs.top.select();
    } else {
      closeMargins();
    }
  }

  function closeMargins() {
    if (marginPanel.hidden) return;
    marginPanel.hidden = true;
    marginButton.setAttribute("aria-expanded", "false");
  }

  async function applyPageMargins() {
    const next = readMargins();
    if (marginProblem(next)) return;
    margins = next;
    closeMargins();
    // The page view carries the margin in its cache key; a forced refresh makes
    // the change visible without waiting for the next keystroke.
    try {
      await rebuild("export");
    } catch (error) {
      toast(errorText(error), "error");
      return;
    }
    if (previewMode === "pages") refreshPdf({ force: true });
  }

  document.addEventListener("mousedown", (event) => {
    if (!marginPanel.hidden && !marginControl.contains(event.target)) closeMargins();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !marginPanel.hidden) {
      closeMargins();
      marginButton.focus();
    }
  });

  const previewBar = el(
    "div",
    { class: "preview-bar" },
    el("div", { class: "segmented" }, pagesButton, liveButton),
    el("div", { class: "preview-tools" }, zoomOut, zoomLabel, zoomIn, fitButton),
    pdfPageLabel,
    pdfStatus,
    el("span", { class: "spacer" }),
    marginControl,
    refreshButton,
  );

  // The live frame carries the report at its real print size: 7 pt on a page of
  // the chosen margins. Unscaled in a column it is unreadable, so the body is
  // laid out at the print text width and zoomed to fill the pane — the same
  // width the page view shows.
  function fitLive() {
    if (frameWrap.hidden) return;
    const doc = frame.contentDocument;
    if (!doc || !doc.body) return;
    const textWidthPx = ((210 - margins.left - margins.right) * 96) / 25.4;
    // The page-first window is sized in the PDF's points; the body is laid out
    // in CSS pixels, so it takes the ratio the box already carries.
    const scale = pageFirst
      ? pageFirst.textZoom
      : Math.min(2, Math.max(0.35, frameWrap.clientWidth / textWidthPx));
    doc.body.style.width = `${textWidthPx}px`;
    doc.body.style.margin = "0 auto";
    doc.body.style.zoom = String(scale);
  }

  frame.addEventListener("load", () => {
    fitLive();
    // The live frame is zoomed to fill the pane. Printing it while zoomed
    // scaled the whole plan (a 118% font, not the 100% Save as PDF writes).
    // Reset the zoom for the print job, then re-fit the preview afterwards.
    const doc = frame.contentDocument;
    const view = frame.contentWindow;
    if (!doc || !view) return;
    view.addEventListener("beforeprint", () => {
      doc.body.style.zoom = "1";
    });
    view.addEventListener("afterprint", fitLive);
  });
  new ResizeObserver(fitLive).observe(frameWrap);

  const previewPane = el("div", { class: "preview-pane" }, previewBar, frameWrap, pdfWrap);
  frameWrap.hidden = true;
  previewPane.classList.add("is-pages");
  modeButtons.pages.classList.add("on");

  window.addEventListener(
    "resize",
    debounce(() => {
      // The preview is placed from the pane's size; a resize during the print
      // window has to move it, not just re-fit a document that is not there.
      if (pageFirst) showPageFirst();
      else if (previewMode === "pages") viewer.refit();
    }, 150),
  );

  const saveButton = el(
    "button",
    {
      class: "btn ghost small",
      onClick: async () => {
        try {
          const html = await ensureHtml("export");
          const path = await api.saveReport(html, "lifting-plan.html");
          if (path) {
            lastSavedPath = path;
            lastSavedHtml = html;
            toast(`Report saved to ${path}`, "ok");
          }
        } catch (error) {
          toast(errorText(error), "error");
        }
      },
    },
    svgIcon("code", 15),
    "Save as HTML...",
  );

  const printButton = el(
    "button",
    {
      class: "btn wide",
      onClick: async () => {
        try {
          await ensureHtml("export");
          frame.contentWindow.focus();
          frame.contentWindow.print();
        } catch (error) {
          toast(errorText(error), "error");
        }
      },
    },
    svgIcon("print", 15),
    "Print",
  );

  // The plan file: the inputs and the report settings, saved only when the
  // operator chooses. Opening one applies it atomically; the engine recomputes.
  function reportSettings() {
    return {
      sections: Object.keys(sections).filter((key) => sections[key]),
      page_breaks: [...pageBreaks],
      diagram: diagramInput.checked,
      diagram_state: captureDiagramState(),
      signoff: { ...signoff },
      footer_text: footerText,
      margins: { ...margins },
      diagram_scale: diagramScale,
      issued_at: issuedAt,
    };
  }

  function planFileName() {
    // A reference can carry anything; the file name cannot.
    const reference = signoff.reference
      .trim()
      .replace(/[^A-Za-z0-9._-]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 80);
    return reference ? `${reference}.lpc.json` : "lifting-plan.lpc.json";
  }

  function applyPlan(file) {
    const report = file.report || {};
    store.setState({ ...file.state, chart_table: null });
    applyDiagramState(report.diagram_state);

    const enabled = new Set(Array.isArray(report.sections) ? report.sections : []);
    for (const key of Object.keys(sections)) {
      const on = enabled.has(key);
      sections[key] = on;
      checkBoxes[key].checked = on;
      breakBoxes[key].disabled = !on;
    }
    pageBreaks.clear();
    for (const key of Array.isArray(report.page_breaks) ? report.page_breaks : []) {
      if (key in breakBoxes && sections[key]) pageBreaks.add(key);
    }
    for (const [key, input] of Object.entries(breakBoxes)) {
      input.checked = pageBreaks.has(key);
    }

    for (const [key] of planFields) {
      const value =
        report.signoff && typeof report.signoff[key] === "string"
          ? report.signoff[key]
          : "";
      signoff[key] = value;
      if (signoffInputs[key]) signoffInputs[key].value = value;
    }

    if (typeof report.footer_text === "string") {
      footerText = report.footer_text;
      if (footerInput) footerInput.value = footerText;
    }

    if (report.margins && typeof report.margins === "object") {
      for (const [key] of marginSides) {
        const value = Number(report.margins[key]);
        if (Number.isFinite(value)) marginInputs[key].value = String(value);
      }
      const next = readMargins();
      if (!marginProblem(next)) {
        margins = next;
        updateMarginHint();
      }
    }

    if (Number.isFinite(report.diagram_scale)) {
      diagramScale = Math.min(100, Math.max(25, report.diagram_scale));
      diagramScaleInput.value = String(diagramScale);
    }
    diagramInput.checked = report.diagram !== false;
    diagramScaleInput.disabled = !diagramInput.checked;

    if (typeof report.issued_at === "string" && report.issued_at) {
      issuedAt = report.issued_at;
      issuedFoot.textContent = `Issued ${issuedAt} — kept with the plan.`;
    }

    lastSavedPath = null;
    lastSavedHtml = "";
    lastPdfHtml = "";
    schedulePreview(0);
    schedulePdf(0);
  }

  async function savePlan() {
    try {
      // The workbook's table view is presentation only; leave it out of the file.
      const { chart_table: _table, ...state } = store.state;
      const path = await api.savePlan(state, reportSettings(), planFileName());
      if (path) toast(`Plan saved to ${path}`, "ok");
    } catch (error) {
      toast(errorText(error), "error");
    }
  }

  async function openPlan() {
    try {
      const file = await api.openPlan();
      if (!file) return;
      applyPlan(file);
      toast("Plan opened.", "ok");
    } catch (error) {
      toast(errorText(error), "error");
    }
  }

  const savePlanButton = el(
    "button",
    { class: "btn ghost small", onClick: savePlan },
    svgIcon("file", 15),
    "Save plan...",
  );
  const openPlanButton = el(
    "button",
    { class: "btn ghost small", onClick: openPlan },
    svgIcon("file", 15),
    "Open plan...",
  );

  const pdfButton = el(
    "button",
    {
      class: "btn primary wide",
      onClick: async () => {
        try {
          const html = await ensureHtml("export");
          // The footer is drawn onto the PDF's pages after printing, so the
          // export needs the same reference and credit the preview showed.
          const path = await api.savePdf(
            html,
            "lifting-plan.pdf",
            {
              reference: signoff.reference,
              center: footerText,
            },
            margins,
          );
          if (path) {
            toast(`PDF saved to ${path}`, "ok");
          }
        } catch (error) {
          toast(errorText(error), "error");
        }
      },
    },
    svgIcon("file", 15),
    "Save as PDF...",
  );

  const openButton = el(
    "button",
    {
      class: "btn ghost small",
      onClick: async () => {
        try {
          // Never open a plan from before the latest edit. Reuse the saved file
          // only when it is byte-identical to the current export.
          const html = await ensureHtml("export");
          let path = lastSavedPath;
          if (!path || lastSavedHtml !== html) {
            path = await api.saveReport(html, "lifting-plan.html");
            if (path) {
              lastSavedPath = path;
              lastSavedHtml = html;
            }
          }
          if (path) await api.openReportFile(path);
        } catch (error) {
          toast(errorText(error), "error");
        }
      },
    },
    svgIcon("external", 15),
    "Open in browser",
  );

  const root = el(
    "div",
    { class: "page" },
    el(
      "div",
      { class: "report-layout" },
      el(
        "div",
        { class: "stack sticky pane" },
        card({
          title: "Report sections",
          body: el(
            "div",
            { class: "stack" },
            ...Object.entries(checkNodes).flatMap(([key, [title, desc]]) => {
              const row = el(
                "div",
                { class: "section-row" },
                el(
                  "label",
                  { class: "check" },
                  checkBoxes[key],
                  el("span", {}, el("div", { class: "t", text: title }), el("div", { class: "d", text: desc })),
                ),
                el(
                  "label",
                  { class: "check break" },
                  breakBoxes[key],
                  el("span", { class: "d", text: "New page" }),
                ),
              );
              return key === "crane" ? [row, diagramRow] : [row];
            }),
          ),
          foot: el("span", { class: "faint", text: "The preview follows the other tabs live." }),
        }),
        card({
          title: "Plan details",
          body: el(
            "div",
            { class: "stack" },
            ...planFields.map(([key, label]) => {
              const input = textInput({
                value: signoff[key],
                placeholder: key === "reference" ? "LP-YYYY-NNN" : "",
                onInput: (value) => {
                  signoff[key] = value;
                  schedulePreview(0);
                },
              });
              signoffInputs[key] = input;
              // The page view is a print, so it redraws when the field is
              // finished with, not on every keystroke.
              input.addEventListener("blur", () => schedulePdf(0));
              return field({ label, input });
            }),
          ),
          foot: issuedFoot,
        }),
        card({
          title: "Footer",
          body: el(
            "div",
            { class: "stack" },
            field({
              label: "Centre text",
              input: (() => {
                const input = textInput({
                  value: footerText,
                  onInput: (value) => {
                    footerText = value;
                    schedulePreview(0);
                  },
                });
                input.addEventListener("blur", () => schedulePdf(0));
                footerInput = input;
                return input;
              })(),
            }),
          ),
          foot: el("span", { class: "faint", text: "Printed at the centre of every page." }),
        }),
        card({
          title: "Export",
          body: el(
            "div",
            { class: "stack" },
            el("div", { class: "row wrap" }, savePlanButton, openPlanButton),
            pdfButton,
            printButton,
            el("div", { class: "row wrap" }, saveButton, openButton),
          ),
          foot: el("span", { class: "faint", text: "No plan is kept between launches. Save plan writes a file you choose; Open plan replaces the current plan. Save as PDF writes A4 with the margins set in the preview bar and the footer on every page. Saved HTML needs its KaTeX folder beside it; keep Default margins for either print path." }),
        }),
      ),
      previewPane,
    ),
  );

  const schedulePreview = debounce(() => {
    // Only the visible mode pays for a build. With Pages open the live frame is
    // hidden, so the page view is the one that catches up; switching back to
    // Live rebuilds the 2x frame.
    if (previewMode === "pages") {
      schedulePdf();
      return;
    }
    rebuild("preview");
  }, 250);

  async function buildNow(quality) {
    const include = Object.entries(sections)
      .filter(([key, on]) => on && key !== "plan" && key !== "lines")
      .map(([key]) => key);
    // The plan head always prints. The report screen's Plan details tick only
    // drops the reference and sign-off row; `no-lines` drops the line lists.
    if (!sections.plan) include.push("no-plan");
    if (!sections.lines) include.push("no-lines");
    try {
      const captureStarted = performance.now();
      const diagram = diagramInput.checked
        ? captureWorkingDiagram({
            scale: quality === "export" ? 3 : 2,
            format: "svg",
            diagramScale,
          })
        : null;
      if (diagramInput.checked && !diagram) diagramInput.checked = false;
      if (diagramInput.checked) timed("diagram", captureStarted, quality);

      const inputs = {
        state: store.state,
        include,
        issuedAt,
        signoff,
        footerText,
        margins,
        pageBreaks: [...pageBreaks],
        diagramScale,
        diagram,
        quality,
      };
      const key = buildReportKey(inputs);
      if (key === lastKey) {
        window.uilog && window.uilog(`report build: skipped (${quality}, unchanged)`);
        return lastHtml;
      }

      const buildStarted = performance.now();
      const html = await api.buildReport(
        store.state,
        include,
        issuedAt,
        signoff,
        diagram,
        footerText,
        margins,
        [...pageBreaks],
        diagramScale,
      );
      lastHtml = html;
      lastKey = key;
      lastQuality = quality;
      timed("build", buildStarted, quality);
      // srcdoc pages do not resolve the wrapper's relative asset paths, so the
      // stylesheet and scripts are pinned against the app's own base URL. The
      // frame is kept current even for an export build: the screen opens on
      // Pages, and switching to Live must not show an empty frame.
      const katexBase = new URL("vendor/katex/", document.baseURI).href;
      frame.srcdoc = html.split('"vendor/katex/').join(`"${katexBase}`);
      return html;
    } catch (error) {
      if (quality === "preview") {
        frame.srcdoc = `<p style="font-family: sans-serif; color: #9b1c1c; padding: 16px">${escapeHtml(errorText(error))}</p>`;
        return lastHtml;
      }
      throw error;
    }
  }

  // One build at a time, and a later edit replaces the pending one: a reader
  // who leaves a field while the report is rebuilding gets the latest text, not
  // the build that started first.
  const build = createSingleFlight(buildNow);

  function rebuild(quality = "preview") {
    return build(quality);
  }

  async function ensureHtml(quality = "preview") {
    return ensureQuality(
      quality,
      () => ({ html: lastHtml, quality: lastQuality }),
      rebuild,
    );
  }

  function timed(label, started, detail = "") {
    const ms = Math.round(performance.now() - started);
    window.uilog && window.uilog(`report ${label}: ${ms}ms${detail ? ` ${detail}` : ""}`);
    return ms;
  }

  function footerParams() {
    return { reference: signoff.reference, center: footerText };
  }

  // The printed page 1 takes about a second to produce on a long plan. While it
  // prints, the live frame — which already holds the export HTML — is shown
  // through a page-shaped window, so the wait has the real report in it. The
  // PDF replaces it when it arrives and stays the authoritative page.
  function showPageFirst() {
    if (previewMode !== "pages" || viewer.pages > 0) return;
    const visible = viewer.element.getBoundingClientRect();
    // The pane's own padding is the page's gutter; read it rather than copy it.
    const gutter = parseFloat(getComputedStyle(viewer.element).paddingTop) || 18;
    // The viewer fits to its content box, which excludes the scrollbar; the
    // bounding rect does not, so the two must not be mixed. The page starts one
    // gutter in and is clipped at the scrollport's bottom edge.
    const width = viewer.element.clientWidth;
    const available = viewer.element.clientHeight - gutter;
    const box = pageFirstBox({ viewerWidth: width, margins });
    if (!box || !(available > 0)) return;
    pageFirst = box;
    const host = previewPane.getBoundingClientRect();
    const inner = width - gutter * 2;
    // Only the part of the page the pane can show: the page is taller than the
    // pane at fit width, and the PDF is clipped at the same edge.
    const clipped = box.height > available;
    frameWrap.classList.add("page-first");
    frameWrap.classList.toggle("page-first-clipped", clipped);
    frameWrap.hidden = false;
    frameWrap.style.top = `${visible.top - host.top + gutter}px`;
    frameWrap.style.left = `${
      visible.left - host.left + gutter + Math.max(0, (inner - box.width) / 2)
    }px`;
    frameWrap.style.width = `${box.width}px`;
    frameWrap.style.height = `${clipped ? available : box.height}px`;
    frameWrap.style.padding = `${box.padding.top}px ${box.padding.right}px ${
      clipped ? 0 : box.padding.bottom
    }px ${box.padding.left}px`;
    fitLive();
    pdfSkeleton.hidden = true;
    pdfPageLabel.textContent = "Page 1";
  }

  function hidePageFirst() {
    if (!frameWrap.classList.contains("page-first")) return;
    frameWrap.classList.remove("page-first", "page-first-clipped");
    pageFirst = null;
    for (const name of ["top", "left", "width", "height", "padding"]) {
      frameWrap.style[name] = "";
    }
    frameWrap.hidden = previewMode !== "live";
    pdfSkeleton.hidden = viewer.pages > 0;
    if (viewer.pages === 0) pdfPageLabel.textContent = "No pages";
    if (!frameWrap.hidden) fitLive();
  }

  function setPreviewMode(mode) {
    if (mode === previewMode) return;
    previewMode = mode;
    for (const [key, button] of Object.entries(modeButtons)) {
      button.classList.toggle("on", key === mode);
    }
    hidePageFirst();
    frameWrap.hidden = mode !== "live";
    pdfWrap.hidden = mode !== "pages";
    if (mode === "live") {
      fitLive();
      // The export build may be the last one; the live frame still has that
      // HTML, but the preview quality follows the next preview build.
      if (lastQuality !== "preview") rebuild("preview");
    }
    previewPane.classList.toggle("is-pages", mode === "pages");
    if (mode === "pages") refreshPdf();
  }

  async function refreshPdf({ force = false } = {}) {
    if (previewMode !== "pages") return;
    if (pdfBusy) {
      pdfStale = true;
      return;
    }
    pdfBusy = true;
    pdfStatus.textContent = "Rendering…";
    // Only the first render needs the page shape; a re-render keeps the pages
    // already on screen until the new PDF replaces them.
    pdfSkeleton.hidden = viewer.pages > 0;
    // A first render opens at fit-width, so the view keeps tracking the pane.
    // Only a re-render puts the reader back where they were.
    const hadPages = viewer.pages > 0;
    const zoomBefore = hadPages ? viewer.zoom : 0;
    const scrollBefore = hadPages ? viewer.element.scrollTop : 0;
    try {
      const html = await ensureHtml("export");
      if (!force && html === lastPdfHtml) return;
      showPageFirst();
      const previewStarted = performance.now();
      const bytes = await api.previewPdf(html, footerParams(), margins);
      // Tauri returns the raw response as an ArrayBuffer; accept a typed array
      // as well so the viewer does not depend on that detail.
      const data = bytes instanceof ArrayBuffer || ArrayBuffer.isView(bytes)
        ? new Uint8Array(bytes.buffer ?? bytes, bytes.byteOffset ?? 0, bytes.byteLength ?? undefined)
        : new Uint8Array(bytes);
      // A parser that never settles would leave the preview standing forever.
      await withTimeout(
        viewer.show(data),
        15000,
        "the preview did not finish loading.",
      );
      lastPdfHtml = html;
      // Keep the reader where they were: same zoom, same scroll.
      if (zoomBefore > 0 && Math.abs(zoomBefore - viewer.zoom) > 0.001) {
        viewer.setZoom(zoomBefore);
      }
      if (scrollBefore > 0) viewer.element.scrollTop = scrollBefore;
      timed("preview", previewStarted, "export");
    } catch (error) {
      // A timed-out show may still be running; this stops it from taking the
      // viewer a second time after the fallback.
      viewer.abandon();
      const message = errorText(error);
      // A page view needs the print path. When it is unavailable, say why and
      // fall back to the live preview rather than showing an empty pane.
      if (!/superseded/i.test(message)) {
        toast(`Page view unavailable: ${message}`, "error");
        setPreviewMode("live");
      }
    } finally {
      hidePageFirst();
      pdfBusy = false;
      pdfSkeleton.hidden = true;
      pdfStatus.textContent = "";
      if (pdfStale) {
        pdfStale = false;
        schedulePdf();
      }
    }
  }

  // A page view costs a print, so it waits for a pause in the typing and never
  // queues a second render behind a running one.
  const schedulePdf = debounce(() => {
    if (previewMode === "pages") refreshPdf();
  }, 900);

  function setSections(list) {
    for (const key of Object.keys(sections)) sections[key] = list.includes(key);
    // A report opened from another tab always carries the plan header and the
    // line lists; only this screen's own checkboxes can hide them.
    sections.plan = true;
    sections.lines = true;
    for (const key of Object.keys(sections)) {
      checkBoxes[key].checked = sections[key];
      breakBoxes[key].disabled = !sections[key];
      if (!sections[key]) {
        breakBoxes[key].checked = false;
        pageBreaks.delete(key);
      }
    }
    schedulePreview(0);
  }

  function sync() {
    // The preview depends on the whole state, so it is refreshed on every
    // publish; nothing else here is stateful.
    schedulePreview();
  }

  // The page view costs a print: it is drawn when the tab is opened, not at
  // launch and not on every keystroke.
  function show() {
    if (previewMode === "pages") refreshPdf();
  }

  return { root, sync, show, render: () => {}, setSections };
}
