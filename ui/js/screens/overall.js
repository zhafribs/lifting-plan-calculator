// Overall Weight: the load lines and the tackle, and the figure every other
// screen checks against.

import { el, svgIcon } from "../dom.js";
import {
  card,
  clearButton,
  emptyState,
  exampleButton,
  kvRows,
  numberInput,
  reportButton,
  selectInput,
  textInput,
  withUnit,
} from "../components.js";
import { fmt } from "../format.js";
import { blankLoadItem, blankTackleItem } from "../store.js";


export function createOverallScreen(ctx) {
  const { store, catalog } = ctx;
  let structure = "";
  let safetyShown = null;
  let loadTotalNodes = [];
  let tackleTotalNodes = [];

  const loadRows = el("div", { class: "rows" });
  const tackleRows = el("div", { class: "rows" });
  const loadEmpty = emptyState("No load items yet. Add the first thing you are lifting.");
  const tackleEmpty = emptyState(
    "No lifting tackle yet. Add shackles, strops, the hook block — anything that rides with the load.",
  );
  const summaryBox = el("div", {});
  const safetyChoices = el("div", {
    class: "safety-choices",
    role: "radiogroup",
    "aria-label": "Safety factor",
  });
  const startRule = (catalog.safety_rules || []).find(
    (rule) => rule.key === store.state.safety,
  );
  const nextStepText = el("p", {
    class: "muted small",
    style: { margin: "0 0 12px" },
    text:
      "The crane must be charted for at least the minimum rating shown above " +
      `at the working radius — that is the ${startRule?.usage_label ?? "80%"} allowable window.`,
  });

  // The three rules, as radios rather than a select: the trade-off each one
  // makes is read before it is chosen, not after. The options are built once;
  // later changes only move the tick, so a keyboard user keeps their focus.
  let safetyBuilt = false;
  function paintSafety(state) {
    if (!safetyBuilt) {
      safetyBuilt = true;
      safetyChoices.replaceChildren(
        ...(catalog.safety_rules || []).map((rule) => {
          const radio = el("input", { type: "radio", name: "safety-rule" });
          radio.dataset.key = rule.key;
          radio.addEventListener("change", () => {
            if (!radio.checked) return;
            store.update((s) => {
              s.safety = rule.key;
            });
          });
          return el(
            "label",
            { class: "check" },
            radio,
            el(
              "span",
              { class: "safety-text" },
              el("span", { class: "t", text: rule.label }),
              el("span", { class: "d", text: rule.detail }),
            ),
          );
        }),
      );
    }
    for (const radio of safetyChoices.querySelectorAll('input[type="radio"]')) {
      radio.checked = radio.dataset.key === state.safety;
    }
  }

  const addLoad = el(
    "button",
    {
      class: "btn add wide",
      onClick: () => {
        if (store.state.load_items.length >= 500) {
          ctx.toast("A plan can have at most 500 load lines.", "error");
          return;
        }
        store.update((state) => {
          state.load_items.push({
            ...blankLoadItem(),
            lift: state.load_items.at(-1)?.lift?.trim() || "Lift 1",
          });
        });
      },
    },
    svgIcon("plus", 15),
    "Add load item",
  );

  const addTackle = el(
    "button",
    {
      class: "btn add wide",
      onClick: () => {
        if (store.state.tackle_items.length >= 500) {
          ctx.toast("A plan can have at most 500 tackle lines.", "error");
          return;
        }
        store.update((state) => {
          state.tackle_items.push({
            ...blankTackleItem(),
            lift: state.tackle_items.at(-1)?.lift?.trim() || "Lift 1",
          });
        });
      },
    },
    svgIcon("plus", 15),
    "Add tackle item",
  );

  const root = el(
    "div",
    { class: "page" },
    el(
      "div",
      { class: "grid-main" },
      el(
        "div",
        { class: "stack pane" },
        card({
          title: "Safety factor",
          note: "The crane capacity rule",
          body: el(
            "div",
            {},
            safetyChoices,
            el("p", {
              class: "muted small",
              style: { margin: "10px 2px 0" },
              text:
                "The required capacity and the crane's allowable usage follow this choice. " +
                "Check the project's own specification before you change it.",
            }),
          ),
        }),
        card({
          title: "Load weight",
          note: "What the crane actually lifts",
          body: el("div", {}, loadRows, loadEmpty, el("div", { class: "mt12" }, addLoad)),
        }),
        card({
          title: "Lifting tackle",
          note: "Rigging that rides with the load",
          body: el(
            "div",
            {},
            tackleRows,
            tackleEmpty,
            el("div", { class: "mt12" }, addTackle),
          ),
        }),
      ),
      el(
        "div",
        { class: "stack sticky pane" },
        card({
          title: "Weight summary",
          body: summaryBox,
          foot: el("span", {
            class: "faint",
            text: "Every other screen checks against the overall weight at the hook.",
          }),
        }),
        card({
          title: "Next step",
          body: el(
            "div",
            {},
            nextStepText,
            el(
              "button",
              {
                class: "btn primary wide",
                onClick: () => ctx.go("crane"),
              },
              svgIcon("crane", 15),
              "Check the crane",
            ),
          ),
        }),
        card({
          title: "Actions",
          body: el(
            "div",
            { class: "row wrap" },
            exampleButton(() =>
              store.update((s) => {
                s.load_items = [
                  {
                    ...blankLoadItem(),
                    name: "Steel Plate",
                    load_type: "fixed",
                    qty: 1,
                    weight_kg: 1500,
                  },
                ];
                s.tackle_items = [
                  {
                    ...blankTackleItem(),
                    description: "2-Leg Chain Sling",
                    qty: 1,
                    weight_kg: 80,
                  },
                ];
              }),
            ),
            reportButton("Show report", () => ctx.showReport(["crane"])),
            clearButton(() =>
              store.update((s) => {
                s.load_items = [blankLoadItem()];
                s.tackle_items = [blankTackleItem()];
              }),
            ),
          ),
          foot: el("span", {
            class: "faint",
            text: "Clear removes every load and tackle line.",
          }),
        }),
      ),
    ),
  );

  // The fields one line type needs. The cell is re-painted whenever the type
  // changes, so the form always shows the measurement it is actually reading.
  function measurementFields(item, index) {
    const set = (patch) => store.update((state) => Object.assign(state.load_items[index], patch));
    const num = (key, unit, label) => {
      const input = numberInput({
        value: item[key],
        onInput: (value) => set({ [key]: value ?? 0 }),
      });
      input.setAttribute("aria-label", label);
      const wrap = withUnit(input, unit);
      wrap.dataset.unit = unit;
      return wrap;
    };
    if (item.load_type === "per_metre") {
      return [
        num("length_m", "m", "Length"),
        num("kg_per_metre", "kg/m", "Weight per metre"),
      ];
    }
    if (item.load_type === "per_volume") {
      return [num("volume_m3", "m3", "Volume"), num("density_kg_m3", "kg/m3", "Density")];
    }
    return [num("weight_kg", "kg", "Weight")];
  }

  function buildRows(state) {
    loadRows.replaceChildren();
    tackleRows.replaceChildren();
    loadTotalNodes = [];
    tackleTotalNodes = [];

    state.load_items.forEach((item, index) => {
      const total = el("span", { class: "line-total empty", text: "—" });
      const measure = el("div", { class: "row-measure" });
      const paintMeasure = () => measure.replaceChildren(...measurementFields(item, index));
      paintMeasure();
      const remove = el(
        "button",
        {
          class: "icon-btn remove",
          title: "Remove load line",
          "aria-label": "Remove load line",
          onClick: () =>
            store.update((s) => {
              s.load_items.splice(index, 1);
            }),
        },
        svgIcon("close", 14),
      );
      const nameInput = textInput({
        value: item.name,
        placeholder: "e.g. steel plate",
        onInput: (value) =>
          store.update((s) => {
            s.load_items[index].name = value;
          }),
      });
      nameInput.className = "row-name";
      nameInput.setAttribute("aria-label", "Description");
      const liftInput = textInput({
        value: item.lift ?? "Lift 1",
        placeholder: "Lift 1",
        onInput: (value) =>
          store.update((s) => {
            s.load_items[index].lift = value;
          }),
      });
      liftInput.className = "row-lift";
      liftInput.setAttribute("aria-label", "Lift group");
      const typeSelect = selectInput({
        options: catalog.load_types.map((type) => ({ key: type.key, label: type.label })),
        value: item.load_type,
        onChange: (value) => {
          store.update((s) => {
            s.load_items[index].load_type = value;
          });
          paintMeasure();
        },
      });
      typeSelect.classList.add("row-mode");
      typeSelect.setAttribute("aria-label", "Measured by");
      const qtyInput = numberInput({
        value: item.qty,
        placeholder: "qty",
        onInput: (value) =>
          store.update((s) => {
            s.load_items[index].qty = Math.max(1, Math.round(value ?? 1));
          }),
      });
      qtyInput.classList.add("row-qty");
      qtyInput.setAttribute("aria-label", "Quantity");
      loadRows.append(
        el(
          "div",
          { class: "row-card load-row" },
          el("div", { class: "row-identity" }, liftInput, nameInput, total),
          el(
            "div",
            { class: "row-working" },
            typeSelect,
            el("span", { class: "row-times", "aria-hidden": "true", text: "×" }),
            qtyInput,
            measure,
          ),
          remove,
        ),
      );
      loadTotalNodes.push(total);
    });

    state.tackle_items.forEach((item, index) => {
      const total = el("span", { class: "line-total empty", text: "—" });
      const remove = el(
        "button",
        {
          class: "icon-btn remove",
          title: "Remove tackle line",
          "aria-label": "Remove tackle line",
          onClick: () =>
            store.update((s) => {
              s.tackle_items.splice(index, 1);
            }),
        },
        svgIcon("close", 14),
      );
      const descInput = textInput({
        value: item.description,
        placeholder: "e.g. 4-leg chain sling",
        onInput: (value) =>
          store.update((s) => {
            s.tackle_items[index].description = value;
          }),
      });
      descInput.className = "row-name";
      descInput.setAttribute("aria-label", "Description");
      const liftInput = textInput({
        value: item.lift ?? "Lift 1",
        placeholder: "Lift 1",
        onInput: (value) =>
          store.update((s) => {
            s.tackle_items[index].lift = value;
          }),
      });
      liftInput.className = "row-lift";
      liftInput.setAttribute("aria-label", "Lift group");
      const qtyInput = numberInput({
        value: item.qty,
        placeholder: "qty",
        onInput: (value) =>
          store.update((s) => {
            s.tackle_items[index].qty = Math.max(0, Math.round(value ?? 0));
          }),
      });
      qtyInput.classList.add("row-qty");
      qtyInput.setAttribute("aria-label", "Quantity");
      const weightInput = numberInput({
        value: item.weight_kg,
        onInput: (value) =>
          store.update((s) => {
            s.tackle_items[index].weight_kg = value ?? 0;
          }),
      });
      weightInput.setAttribute("aria-label", "Weight each");
      const weight = withUnit(weightInput, "kg");
      weight.dataset.unit = "kg";
      tackleRows.append(
        el(
          "div",
          { class: "row-card tackle-row" },
          el("div", { class: "row-identity" }, liftInput, descInput, total),
          el(
            "div",
            { class: "row-working" },
            el("span", { class: "row-times", "aria-hidden": "true", text: "×" }),
            qtyInput,
            el("div", { class: "row-measure" }, weight),
          ),
          remove,
        ),
      );
      tackleTotalNodes.push(total);
    });

    loadEmpty.style.display = state.load_items.length ? "none" : "";
    tackleEmpty.style.display = state.tackle_items.length ? "none" : "";
  }

  function sync(state) {
    const key = `${state.load_items.map((item) => item.id).join(",")}|${state.tackle_items
      .map((item) => item.id)
      .join(",")}`;
    if (key !== structure) {
      structure = key;
      buildRows(state);
    }
    if (state.safety !== safetyShown) {
      safetyShown = state.safety;
      paintSafety(state);
    }
    loadEmpty.style.display = state.load_items.length ? "none" : "";
    tackleEmpty.style.display = state.tackle_items.length ? "none" : "";
  }

  function render(solved) {
    if (!solved) return;
    const setLineTotal = (node, weight) => {
      if (!node) return;
      if (weight === null || weight === undefined) {
        node.textContent = "—";
        node.classList.add("empty");
        return;
      }
      node.classList.remove("empty");
      node.replaceChildren(
        el("span", { class: "total-value", text: fmt(weight, 2, "") }),
        el("span", { class: "total-unit", text: "kg" }),
      );
    };
    (solved.line_weights || []).forEach((weight, index) =>
      setLineTotal(loadTotalNodes[index], weight),
    );
    (solved.tackle_subtotals || []).forEach((weight, index) =>
      setLineTotal(tackleTotalNodes[index], weight),
    );

    const totals = solved.totals;
    const lifts = totals.lifts || [];
    const rule = (catalog.safety_rules || []).find((item) => item.key === totals.safety) ||
      (catalog.safety_rules || [])[0];
    nextStepText.textContent =
      "The crane must be charted for at least the minimum rating shown above at the " +
      `working radius — that is the ${rule?.usage_label ?? "80%"} allowable window.`;
    const liftTotal = (lift) => lift.weight + (lift.tackle || 0);
    const governing = lifts.reduce(
      (best, lift) => (best === null || liftTotal(lift) > liftTotal(best) ? lift : best),
      null,
    );
    summaryBox.replaceChildren(
      ...[
        kvRows([
          [
            lifts.length > 1 ? "Heaviest lift" : "Total load weight",
            fmt(totals.load, 2, "kg"),
            "",
            "one-line",
          ],
          ["Lifting tackle weight", fmt(totals.tackle, 2, "kg"), "", "one-line"],
          [
            "Overall weight",
            fmt(totals.gross, 2, "kg"),
            totals.gross > 0 ? "accent" : "",
            "big one-line",
          ],
          [
            "Min. crane rating",
            fmt(totals.required_chart_capacity, 2, "kg"),
            totals.required_chart_capacity > 0 ? "caution" : "",
            "big one-line",
          ],
        ]),
        lifts.length > 1 && governing
          ? el("p", {
              class: "faint small",
              style: { margin: "8px 2px 0" },
              text: `Heaviest lift: ${governing.name} — ${fmt(liftTotal(governing), 2, "kg")}`,
            })
          : null,
        el("p", {
          class: "faint small",
          style: { margin: "10px 2px 0" },
          text:
            totals.gross > 0
              ? "Look the crane's load chart up at the working radius and make sure it rates at least this figure."
              : "Add a load to size the crane.",
        }),
      ].filter(Boolean),
    );
  }

  return { root, sync, render };
}
