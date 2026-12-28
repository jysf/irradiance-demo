// Monochrome DNG page: open a colour DNG, mix it to one channel, download a
// monochrome DNG. All the work is in demo-core's MonoSession (src/mono.rs);
// this file is UI only.

import init, { MonoSession, mono_presets_json } from "../pkg/irradiance_demo_core.js";

const PREVIEW_MAX = 1600;
const SAMPLE = {
  url: "../sample/nikon-d300s-cc0.dng",
  name: "nikon-d300s-cc0.dng",
  credit: "sample · CC0, raw.pixls.us",
};
const MIX_NOTE = {
  Luminance: "Plain luminance (Rec. 709 weights): what the eye calls brightness. The neutral starting point.",
  Yellow: "Like a yellow filter: blue skies go a little darker and clouds stand out. The classic everyday filter.",
  Green: "Like a green filter: foliage lightens, reds go dark. Flattering for landscapes, harsh on skin.",
  Orange: "Like an orange filter: no blue at all, so skies deepen and skin smooths.",
  Red: "Like a red filter: dramatic, near-black skies; red things turn light.",
  Ortho: "Like orthochromatic film: blind to red, so reds go dark and blues go light. The old-portrait look.",
};

const $ = (id) => document.getElementById(id);
const state = {
  session: null,
  info: null,
  presets: [],
  preset: 0,          // index into presets, or -1 for a custom mix
  custom: [21, 72, 7],
  fileName: "",
  busy: false,
  mixMs: 0,
};

function status(msg, isError = false) {
  const el = $("status");
  el.textContent = msg;
  el.classList.toggle("error", isError);
}
function mb(bytes) { return (bytes / 1048576).toFixed(bytes > 1048576 * 10 ? 0 : 1) + " MB"; }
function fmtInt(n) { return n.toLocaleString("en-US"); }
function errText(e) { return e && e.message ? e.message : String(e); }
// Yield once so the status line paints before synchronous wasm work.
// Not requestAnimationFrame: it never fires in a background tab.
function nextFrame() { return new Promise((r) => setTimeout(r, 30)); }

// ---------- mix controls ----------

function buildPresets() {
  $("presets").replaceChildren(...state.presets.map((p, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "mix";
    b.setAttribute("role", "radio");
    b.textContent = p.name;
    b.addEventListener("click", () => { state.preset = i; applyMix(); });
    return b;
  }));
  const custom = document.createElement("button");
  custom.type = "button";
  custom.className = "mix";
  custom.setAttribute("role", "radio");
  custom.textContent = "Custom";
  custom.addEventListener("click", () => {
    // Start the custom mix from whatever is selected now.
    if (state.preset >= 0) state.custom = currentWeights().map((v) => Math.round(v));
    state.preset = -1;
    applyMix();
  });
  $("presets").append(custom);
}

function currentWeights() {
  if (state.preset >= 0) return state.presets[state.preset].w.map((v) => v * 100);
  return state.custom;
}

function showSliders(w) {
  const sum = w.reduce((a, b) => a + b, 0) || 1;
  [["wr", 0], ["wg", 1], ["wb", 2]].forEach(([id, k]) => {
    $(id).value = String(Math.round(w[k]));
    $(id + "v").textContent = (w[k] / sum * 100).toFixed(1) + "%";
  });
}

function syncControls() {
  const n = state.presets.length;
  [...$("presets").children].forEach((b, i) => {
    const on = state.preset === -1 ? i === n : i === state.preset;
    b.setAttribute("aria-checked", String(on));
  });
  const name = state.preset >= 0 ? state.presets[state.preset].name : "Custom";
  $("mixnote").textContent = state.preset >= 0 ? MIX_NOTE[name] || "" : "Your own weights, normalised to sum to one.";
  showSliders(currentWeights());
}

function sliderParts() {
  return ["wr", "wg", "wb"].map((id) => Number($(id).value));
}

// ---------- rendering ----------

function drawMono() {
  const s = state.session;
  const w = s.preview_width(PREVIEW_MAX);
  const h = s.preview_height(PREVIEW_MAX);
  const data = s.preview(PREVIEW_MAX);
  const c = $("view");
  c.width = w;
  c.height = h;
  c.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(data.buffer, data.byteOffset, data.byteLength), w, h), 0, 0);
  const name = state.preset >= 0 ? state.presets[state.preset].name : "Custom";
  $("viewtag").textContent = `${name} · monochrome preview`;
}

// Draw the embedded JPEG (stored in sensor orientation) upright, at the
// preview's size. The eight TIFF orientations as canvas transforms.
async function drawColour(jpeg, orientation) {
  const box = $("colour");
  if (!jpeg.length) { box.hidden = true; $("comparebtn").hidden = true; return; }
  let img;
  try {
    img = await createImageBitmap(new Blob([jpeg], { type: "image/jpeg" }), { imageOrientation: "none" });
  } catch {
    $("comparebtn").hidden = true;
    return;
  }
  const s = state.session;
  const w = s.preview_width(PREVIEW_MAX);
  const h = s.preview_height(PREVIEW_MAX);
  box.width = w;
  box.height = h;
  const ctx = box.getContext("2d");
  const swap = orientation >= 5 && orientation <= 8;
  const [sw, sh] = swap ? [h, w] : [w, h];
  const t = {
    2: [-1, 0, 0, 1, sw, 0], 3: [-1, 0, 0, -1, sw, sh], 4: [1, 0, 0, -1, 0, sh],
    5: [0, 1, 1, 0, 0, 0], 6: [0, 1, -1, 0, sh, 0], 7: [0, -1, -1, 0, sh, sw], 8: [0, -1, 1, 0, 0, sw],
  }[orientation];
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  if (t) ctx.setTransform(...t);
  ctx.drawImage(img, 0, 0, sw, sh);
  img.close();
  $("comparebtn").hidden = false;
}

function setCompare(on) {
  if ($("comparebtn").hidden) return;
  $("colour").hidden = !on;
  $("view").hidden = on;
  $("comparebtn").setAttribute("aria-pressed", String(on));
  $("viewtag").textContent = on
    ? "colour · the camera's embedded preview"
    : `${state.preset >= 0 ? state.presets[state.preset].name : "Custom"} · monochrome preview`;
}

function renderFacts() {
  const i = state.info;
  const t = Object.fromEntries(i.timings);
  const rows = [
    ["camera", [i.make, i.model].filter(Boolean).join(" ").replace(/^(\w+) \1 /i, "$1 ") || "unknown"],
    ["photosites", `${fmtInt(i.raw_w)} × ${fmtInt(i.raw_h)}`],
    ["output", `${fmtInt(i.out_w)} × ${fmtInt(i.out_h)} · 16-bit · 1 channel`],
    ["read", `${Math.round((t.parse || 0) + (t.unpack || 0))} ms`],
    ["last mix", state.mixMs ? `${Math.round(state.mixMs)} ms` : "reused"],
    ["memory", `${mb(i.plane_bytes * 2)} (raw + mix planes)`],
  ];
  $("facts").replaceChildren(...rows.flatMap(([k, v]) => {
    const dt = document.createElement("dt");
    dt.textContent = k;
    const dd = document.createElement("dd");
    dd.textContent = v;
    return [dt, dd];
  }));
}

function updateLensNote() {
  const on = $("lens").checked;
  $("lensnote").textContent = on
    ? "This lens has a distortion correction. It is written into the DNG for your raw editor to apply; the preview here is uncorrected."
    : "Off: the DNG keeps the lens's native distortion. Chromatic aberration is still corrected in the mix.";
}

// ---------- actions ----------

async function applyMix() {
  const s = state.session;
  if (!s || state.busy) { syncControls(); return; }
  state.busy = true;
  syncControls();
  $("download").disabled = true;
  status("Mixing…");
  await nextFrame();
  try {
    const [r, g, b] = state.custom.map((v) => Math.round(v));
    state.mixMs = state.preset >= 0 ? s.mix_preset(state.preset) : s.mix_custom(r, g, b);
    drawMono();
    setCompare(false);
    renderFacts();
    status("");
    $("download").disabled = false;
  } catch (e) {
    status(`Could not mix: ${errText(e)}`, true);
  } finally {
    state.busy = false;
  }
}

async function openBytes(bytes, meta) {
  status(`Reading ${meta.name}…`);
  await nextFrame();
  let session;
  try {
    session = new MonoSession(bytes);
  } catch (e) {
    status(`Could not open ${meta.name}: ${errText(e)}`, true);
    return;
  }
  if (state.session) state.session.free();
  state.session = session;
  state.info = JSON.parse(session.info_json());
  state.fileName = meta.name;
  const cam = [state.info.make, state.info.model].filter(Boolean).join(" ").replace(/^(\w+) \1 /i, "$1 ") || "Unknown camera";
  $("filename").textContent = meta.name;
  $("filemeta").textContent = `${cam} · ${meta.credit}`;
  $("eyebrow").textContent = `irradiance 0.3.1 · ${cam} · ${fmtInt(state.info.raw_w)} × ${fmtInt(state.info.raw_h)} photosites`;
  $("lensctl").hidden = !state.info.lens_warp;
  updateLensNote();
  $("dlnote").textContent = "";
  $("viewcap").textContent = state.info.jpeg
    ? "Hold the compare button (or C) to see the camera's own colour preview."
    : "This file embeds no colour preview to compare against.";
  await applyMix();
  await drawColour(session.colour_jpeg(), state.info.orientation);
}

async function download() {
  const s = state.session;
  if (!s) return;
  const btn = $("download");
  btn.disabled = true;
  $("dlnote").textContent = "Writing…";
  await nextFrame();
  try {
    const t0 = performance.now();
    const lens = state.info.lens_warp && $("lens").checked;
    const bytes = s.dng(lens);
    const ms = performance.now() - t0;
    const name = state.preset >= 0 ? state.presets[state.preset].name.toLowerCase() : "custom";
    const base = state.fileName.replace(/\.dng$/i, "");
    const url = URL.createObjectURL(new Blob([bytes], { type: "image/x-adobe-dng" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `${base}-mono-${name}.dng`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
    $("dlnote").textContent = `${a.download}: ${mb(bytes.length)}, written in ${Math.round(ms)} ms in your browser${lens ? ", with lens correction" : ""}.`;
  } catch (e) {
    $("dlnote").textContent = `Could not write the DNG: ${errText(e)}`;
  } finally {
    btn.disabled = false;
  }
}

function hasFiles(e) {
  return e.dataTransfer && [...e.dataTransfer.types].includes("Files");
}

async function openFile(file) {
  const buf = new Uint8Array(await file.arrayBuffer());
  await openBytes(buf, { name: file.name, credit: `${mb(file.size)} · read locally` });
}

function wire() {
  $("fileinput").addEventListener("change", async (e) => {
    const f = e.target.files && e.target.files[0];
    if (f) await openFile(f);
    e.target.value = "";
  });
  const drop = $("drop");
  let depth = 0;
  window.addEventListener("dragenter", (e) => { if (hasFiles(e)) { depth++; drop.hidden = false; e.preventDefault(); } });
  window.addEventListener("dragover", (e) => { if (hasFiles(e)) e.preventDefault(); });
  window.addEventListener("dragleave", () => { depth = Math.max(0, depth - 1); if (!depth) drop.hidden = true; });
  window.addEventListener("drop", async (e) => {
    e.preventDefault();
    depth = 0;
    drop.hidden = true;
    const f = e.dataTransfer && e.dataTransfer.files[0];
    if (f) await openFile(f);
  });

  // Sliders: show the normalised weights while dragging, mix on release
  // (a mix of a large file takes a second or more).
  for (const id of ["wr", "wg", "wb"]) {
    $(id).addEventListener("input", () => {
      const parts = sliderParts();
      const sum = parts.reduce((a, b) => a + b, 0) || 1;
      ["wr", "wg", "wb"].forEach((k, j) => { $(k + "v").textContent = (parts[j] / sum * 100).toFixed(1) + "%"; });
    });
    $(id).addEventListener("change", () => {
      const parts = sliderParts();
      if (!parts.some((v) => v > 0)) { status("A custom mix needs at least one channel above zero.", true); syncControls(); return; }
      state.custom = parts;
      state.preset = -1;
      applyMix();
    });
  }

  const cmp = $("comparebtn");
  cmp.addEventListener("pointerdown", (e) => { cmp.setPointerCapture(e.pointerId); setCompare(true); });
  cmp.addEventListener("pointerup", () => setCompare(false));
  cmp.addEventListener("pointercancel", () => setCompare(false));
  document.addEventListener("keydown", (e) => {
    if ((e.key === "c" || e.key === "C") && !e.repeat && !e.metaKey && !e.ctrlKey && !e.altKey && !(e.target instanceof Element && e.target.closest("input"))) setCompare(true);
  });
  document.addEventListener("keyup", (e) => { if (e.key === "c" || e.key === "C") setCompare(false); });

  $("lens").addEventListener("change", updateLensNote);
  $("download").addEventListener("click", download);
}

async function boot() {
  status("Loading the decoder…");
  try {
    await init();
  } catch (e) {
    status(`This browser could not load WebAssembly: ${errText(e)}`, true);
    return;
  }
  state.presets = JSON.parse(mono_presets_json());
  buildPresets();
  syncControls();
  wire();
  status("Fetching the sample DNG…");
  try {
    const res = await fetch(SAMPLE.url);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    await openBytes(new Uint8Array(await res.arrayBuffer()), SAMPLE);
  } catch (e) {
    status(`Could not load the sample (${errText(e)}). Open your own DNG instead.`, true);
  }
}

boot();
