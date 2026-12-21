// The printed diagram keeps one label size across its width scale. The SVG is
// drawn at a fixed viewBox and shown at the chosen percentage of the column, so
// its font size is compensated by the inverse of the scale relative to the
// default 50%.

export const DIAGRAM_SCALE_DEFAULT = 50;
export const SCREEN_LABEL_SCALE = 1.15;
export const PRINT_LABEL_SCALE = 3.0;

export function clampDiagramScale(value) {
  const parsed = Number(value);
  return Number.isFinite(parsed)
    ? Math.min(100, Math.max(25, parsed))
    : DIAGRAM_SCALE_DEFAULT;
}

export function printLabelScale(diagramScale) {
  return PRINT_LABEL_SCALE * (DIAGRAM_SCALE_DEFAULT / clampDiagramScale(diagramScale));
}
