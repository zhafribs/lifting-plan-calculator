import test from "node:test";
import assert from "node:assert/strict";

import {
  DIAGRAM_SCALE_DEFAULT,
  PRINT_LABEL_SCALE,
  clampDiagramScale,
  printLabelScale,
} from "./diagram-scale.js";

test("the printed label keeps its physical size across diagram scales", () => {
  const base = printLabelScale(DIAGRAM_SCALE_DEFAULT);
  assert.equal(base, PRINT_LABEL_SCALE);
  for (const scale of [25, 50, 75, 100]) {
    // The SVG font size times the image's width share is the printed size.
    assert.ok(
      Math.abs(printLabelScale(scale) * scale - base * DIAGRAM_SCALE_DEFAULT) < 1e-9,
      `scale ${scale} changed the printed label size`,
    );
  }
});

test("a missing or wild diagram scale falls back to the default range", () => {
  assert.equal(clampDiagramScale(undefined), DIAGRAM_SCALE_DEFAULT);
  assert.equal(clampDiagramScale(10), 25);
  assert.equal(clampDiagramScale(250), 100);
  assert.equal(printLabelScale(undefined), PRINT_LABEL_SCALE);
});
