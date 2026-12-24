/* PurffleShorts Studio — no framework, no build step. Talks to the local JSON API in studio.py. */
"use strict";
// Learning refresh is handled by the Rust Studio endpoint: /api/learning/refresh

const TOKEN = document.querySelector('meta[name="studio-token"]').content;
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = v => String(v ?? "").replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const I = {
  check: '<svg viewBox="0 0 24 24"><path d="M5 12.5 10 17 19 7"/></svg>',
  x: '<svg viewBox="0 0 24 24"><path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/></svg>',
  info: '<svg viewBox="0 0 24 24"><rect x="3.5" y="3.5" width="17" height="17" rx="2"/><path d="M12 10.5V16M12 7.6v.1"/></svg>',
  play: '<svg viewBox="0 0 24 24"><path d="M8 5.5v13l10-6.5z" fill="currentColor"/></svg>',
  pen: '<svg viewBox="0 0 24 24"><path d="M4 20h4.5L19 9.5 14.5 5 4 15.5z"/><path d="M12.5 7l4.5 4.5"/></svg>',
  up: '<svg viewBox="0 0 24 24"><path d="M6.5 14.5 12 9l5.5 5.5"/></svg>',
  down: '<svg viewBox="0 0 24 24"><path d="M6.5 9.5 12 15l5.5-5.5"/></svg>',
  trash: '<svg viewBox="0 0 24 24"><path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 13h9l1-13M10.5 11v5.5M13.5 11v5.5"/></svg>',
  plus: '<svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>',
  upload: '<svg viewBox="0 0 24 24"><path d="M12 15.5V4M7.5 8.5 12 4l4.5 4.5M4.5 15v4.5h15V15"/></svg>',
  dl: '<svg viewBox="0 0 24 24"><path d="M12 4v11.5M7.5 11l4.5 4.5 4.5-4.5M4.5 15v4.5h15V15"/></svg>',
  yt: '<svg viewBox="0 0 24 24"><rect x="3" y="5.5" width="18" height="13" rx="3.5"/><path d="M10.5 9.5v5l4-2.5z" fill="currentColor"/></svg>',
  spark: '<svg viewBox="0 0 24 24"><path d="M4 18l6.5-6.5M14 4v3M14 11v3M10 7.5h3M15 7.5h3M17.5 14.5l2 2"/><circle cx="14" cy="7.5" r="1.2" fill="currentColor"/></svg>',
  film: '<svg viewBox="0 0 24 24"><rect x="6" y="3.5" width="12" height="17" rx="1.5"/><path d="M6 7.5H3.5M6 12H3.5M6 16.5H3.5M18 7.5h2.5M18 12h2.5M18 16.5h2.5"/></svg>',
  doc: '<svg viewBox="0 0 24 24"><path d="M6 3.5h8.5L19 8v12.5H6z"/><path d="M14 3.5V8h5M9 12.5h6.5M9 16h4.5"/></svg>',
  bulb: '<svg viewBox="0 0 24 24"><rect x="5" y="3.5" width="14" height="17" rx="1.2"/><path d="M8.5 8h7M8.5 11.5h7M8.5 15h4"/></svg>',
  scissors: '<svg viewBox="0 0 24 24"><circle cx="6.5" cy="6.5" r="2.8"/><circle cx="6.5" cy="17.5" r="2.8"/><path d="M8.7 8.2 20 17.5M8.7 15.8 20 6.5"/></svg>',
  chart: '<svg viewBox="0 0 24 24"><path d="M4 20h16M6.5 20v-6M11 20V8M15.5 20v-9M20 20V5"/></svg>',
  refresh: '<svg viewBox="0 0 24 24"><path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4.5v4h-4"/></svg>',
  copy: '<svg viewBox="0 0 24 24"><rect x="8.5" y="8.5" width="11" height="11" rx="1.2"/><path d="M15.5 8.5v-4h-11v11h4"/></svg>',
  arrow: '<svg viewBox="0 0 24 24"><path d="M5 12h13M13.5 7.5 18 12l-4.5 4.5"/></svg>',
};
// One line drawing per format, so the choice reads at a glance.
const G = {
  auto: '<svg viewBox="0 0 24 24"><rect x="3.5" y="3.5" width="17" height="17" rx="2.5"/><circle cx="8.5" cy="8.5" r="1.3" fill="currentColor"/><circle cx="15.5" cy="15.5" r="1.3" fill="currentColor"/><circle cx="12" cy="12" r="1.3" fill="currentColor"/></svg>',
  fantasy: '<svg viewBox="0 0 24 24"><path d="M12 2.5 14.2 9.8 21.5 12l-7.3 2.2L12 21.5l-2.2-7.3L2.5 12l7.3-2.2z"/><path d="m19 2 .7 2.3L22 5l-2.3.7L19 8l-.7-2.3L16 5l2.3-.7z"/></svg>',
  facts: '<svg viewBox="0 0 24 24"><path d="M9 6.5h11M9 12h8M9 17.5h10"/><circle cx="4.8" cy="6.5" r="1.2" fill="currentColor"/><circle cx="4.8" cy="12" r="1.2" fill="currentColor"/><circle cx="4.8" cy="17.5" r="1.2" fill="currentColor"/></svg>',
  story: '<svg viewBox="0 0 24 24"><path d="M3.5 17c3-6 5.5-6 8.5 0s5.5 0 8.5-9"/><circle cx="3.5" cy="17" r="1.5" fill="currentColor"/><path d="M20.5 8V4l-3 1.5"/></svg>',
  listicle: '<svg viewBox="0 0 24 24"><path d="M3.5 20.5h17M9 20.5V9.5h6v11M3.5 20.5v-6.5H9M15 20.5V12.5h5.5v8"/></svg>',
  myth: '<svg viewBox="0 0 24 24"><path d="M3.5 12.5l3 3 5-6"/><path d="M14.5 9l6 6M20.5 9l-6 6"/></svg>',
  quiz: '<svg viewBox="0 0 24 24"><path d="M4 5.5h16v10H11l-4.5 4v-4H4z"/><path d="M10.2 8.7a1.9 1.9 0 1 1 2.6 1.8c-.6.3-.8.6-.8 1.2M12 13.3v.1"/></svg>',
  explainer: '<svg viewBox="0 0 24 24"><circle cx="6.5" cy="12" r="3"/><circle cx="17.5" cy="6.5" r="2.5"/><circle cx="17.5" cy="17.5" r="2.5"/><path d="M9.2 10.7 15.2 7.6M9.2 13.3l6 3.1"/></svg>',
  motivational: '<svg viewBox="0 0 24 24"><path d="M3.5 19.5h4v-4h4v-4h4v-4h5"/><path d="M17 4.5h3.5V8"/></svg>',
  news: '<svg viewBox="0 0 24 24"><rect x="3.5" y="5" width="13" height="14" rx="1"/><path d="M16.5 9h4v8.5a1.5 1.5 0 0 1-3 0M6.5 9h7M6.5 12.5h7M6.5 16h4"/></svg>',
  dialogue: '<svg viewBox="0 0 24 24"><path d="M3.5 4.5h10v7H8l-3 2.5v-2.5H3.5z"/><path d="M16.5 9.5h4v7H19v2.5l-3-2.5h-5.5v-3"/></svg>',
  chat: '<svg viewBox="0 0 24 24"><rect x="6" y="2.5" width="12" height="19" rx="2"/><path d="M8.5 7h5M10.5 10.5h5M8.5 14h4"/><path d="M11 18.5h2"/></svg>',
  reddit: '<svg viewBox="0 0 24 24"><rect x="3.5" y="4" width="17" height="16" rx="1.5"/><path d="M7.5 10.5 9.5 8l2 2.5M9.5 8v6M13.5 9h3.5M13.5 12h3.5M7.5 16.5h9.5"/></svg>',
};

const FORMATS = [
  ["auto", "Main Hybrid", "The complete all-purpose narrated format: stories, mysteries, adventures, comedy, confessional stories, gaming, facts, explainers, quizzes, myth checks, countdowns, motivational stories, news and what-if scenarios. Character Film owns multi-character dialogue, character voices and cinematic cast continuity; Long-form has its own dedicated format."],
  ["fantasy", "Character Film", "A dialogue-led cinematic film with a closed speaking cast, consistent character designs and scene-by-scene visual continuity. Requires a configured AI image provider.", true],
  ["longform", "Long-form Video", "A complete 6–10 minute horizontal YouTube video with chapters, deeper storytelling, more scenes and a proper ending.", true],
];
const MULTI = new Set(["dialogue", "chat", "fantasy"]);
const STAGES = [["topic", "Topic"], ["script", "Script"], ["review", "Review"], ["voice", "Voice"], ["footage", "Footage"],
  ["captions", "Captions"], ["render", "Render"], ["check", "Check"], ["upload", "Upload"]];
const STATUS_CHIP = { uploaded: "ok", scheduled: "blue", rendered: "accent", queued: "", failed: "bad" };
const VIEW_NO = { create: "01", library: "02", queue: "03", ideas: "04", clip: "05", channel: "06", growth: "07", learning: "08", system: "09", "3d": "10" };
// The page heading: a numbered eyebrow, the title and one line of what the page is for.
function head(view, title, text, aside = "") {
  return `<div class="page-head"><div><p class="eyebrow"><b>${VIEW_NO[view] || "00"}</b>Studio</p><h1>${title}</h1>${text ? `<p>${text}</p>` : ""}</div>${aside}</div>`;
}
// A sheet's heading: its number in the brief, the title, and anything that sits on the right.
const sh = (n, title, aside = "") => `<header class="sheet-h"><span class="n">${n}</span><h2>${title}</h2>${aside ? `<span class="aside">${aside}</span>` : ""}</header>`;
const empty = (k, title, text) => `<div class="empty" data-k="${k}"><b>${title}</b>${text}</div>`;
const KIND_ICON = { make: I.film, draft: I.pen, clip: I.scissors, plan: I.bulb, upload: I.upload, stats: I.chart, learn: I.spark };

const store = {
  get(k, d) { try { const v = localStorage.getItem("purffle." + k); return v == null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) { try { localStorage.setItem("purffle." + k, JSON.stringify(v)); } catch { /* private mode: fine */ } },
};

async function get(url) {
  const r = await fetch(url, { cache: "no-store", headers: { "X-Studio-Token": TOKEN } });
  const data = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(data.error || r.statusText);
  return data;
}
async function post(url, body) {
  const r = await fetch(url, { method: "POST", headers: { "Content-Type": "application/json", "X-Studio-Token": TOKEN }, body: JSON.stringify(body || {}) });
  const data = await r.json().catch(() => ({}));
  if (r.status === 403 && data.error === "bad token") {  // the server restarted with a new session token
    throw new Error("The Studio was restarted. Reload this page to continue (your form and draft are kept).");
  }
  if (!r.ok) throw new Error(data.error || r.statusText);
  return data;
}

const S = {
  info: null, options: null, jobs: [], view: "create",
  form: store.get("form", {}), draft: store.get("draft", null), createJob: store.get("createJob", null),
  lib: { status: "", q: "", page: 0, pageSize: 40 }, seen: new Map(), voices: {}, live: false,
};

// ------------------------------------------------------------------ helpers
function toast(html, kind = "info", ms = 5200) {
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  el.innerHTML = `${kind === "ok" ? I.check : kind === "bad" ? I.x : I.info}<div>${html}</div>`;
  $("#toasts").append(el);
  setTimeout(() => el.remove(), ms);
}
function paint(root = document) {  // CSP forbids inline styles: sizes are applied from data attributes
  $$("[data-w]", root).forEach(el => { el.style.width = Math.max(0, Math.min(100, +el.dataset.w)) + "%"; });
  $$("[data-p]", root).forEach(el => { el.style.setProperty("--p", el.dataset.p); el.style.setProperty("--c", scoreColor(+el.dataset.p)); });
}
const scoreColor = p => p >= 75 ? "var(--ok)" : p >= 55 ? "var(--accent)" : "var(--bad)";
const fmtSec = s => s == null ? "" : s >= 60 ? `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, "0")}` : `${Math.round(s)}s`;
const fmtNum = n => n == null ? "–" : Number(n).toLocaleString();
function ago(ts) {
  if (!ts) return "";
  const t = typeof ts === "number" ? ts * 1000 : Date.parse(ts);
  const s = Math.max(0, (Date.now() - t) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return new Date(t).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}
function seg(name, opts, cur) {
  return `<div class="seg" role="group">${opts.map(([v, label]) =>
    `<button type="button" data-seg="${name}" data-v="${esc(v)}" aria-pressed="${String(v) === String(cur)}">${label}</button>`).join("")}</div>`;
}
function sel(name, opts, cur) {
  return `<select data-f="${name}">${opts.map(([v, label]) => `<option value="${esc(v)}"${String(v) === String(cur) ? " selected" : ""}>${esc(label)}</option>`).join("")}</select>`;
}
const shortTitle = t => (t || "").replace(/\s*#shorts$/i, "");
const words = t => (t || "").trim().split(/\s+/).filter(Boolean).length;
const saveForm = () => store.set("form", S.form);
const saveDraft = () => store.set("draft", S.draft);

// ------------------------------------------------------------------ theme (light, dark, or the system's)
function applyTheme(t) {
  if (t === "light" || t === "dark") document.documentElement.dataset.theme = t;
  else delete document.documentElement.dataset.theme;
  $$("[data-theme-set]").forEach(b => b.setAttribute("aria-pressed", String(b.dataset.themeSet === (t || "auto"))));
  const dark = t === "dark" || (t !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
  const meta = $('meta[name="theme-color"]');
  if (meta) meta.content = dark ? "#11100e" : "#f2eee5";
}
applyTheme(store.get("theme", "auto"));
document.addEventListener("click", e => {
  const b = e.target.closest("[data-theme-set]");
  if (b) { store.set("theme", b.dataset.themeSet); applyTheme(b.dataset.themeSet); }
});

// ------------------------------------------------------------------ boot & routing
async function boot() {
  try {
    [S.info, S.options] = await Promise.all([get("/api/info"), get("/api/options")]);
  } catch (e) {
    $("#main").innerHTML = empty("NO SIGNAL", "Can't reach the Studio server", esc(e.message));
    return;
  }
  const i = S.info;
  S.form = Object.assign({
    mode: "topic", topic: "", url: "", creative_brief: "", style: "auto", language: i.language, duration: i.duration, mature_tone: false,
    aspect: ["9:16", "16:9", "1:1", "4:5", "2:3", "3:2", "3:4", "21:9"].includes(i.aspect) ? i.aspect : "9:16", caption_style: i.caption_style,
    caption_position: i.caption_position, grade: "random", transition: "random", review: i.review, tts: i.tts,
    voice: "", voice_b: "", provider: "", model: "", also_langs: (i.also_languages || []).join(", "), music: true,
    upload: false, offline: !i.llm_ok, visual_mode: "match", visuals: i.visuals, background: "", layout: "full", sfx: true, emphasis: true,
    emoji: true, resolution_quality: "1080p",
  }, S.form);
  if (!i.llm_ok) S.form.offline = true;
  // Publishing is opt-in per video; visibility is a separate persistent Studio setting.
  S.form.upload = false;
  saveForm();
  status();
  document.addEventListener("keydown", e => {
    if (e.key === "Escape") closeDrawer();
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter" && S.view === "create") startMake();
  });
  $("#drawer").addEventListener("click", e => { if (e.target.closest("[data-close]")) closeDrawer(); });
  route();
  initStudioMotion();
  tick();
  connectEvents();
  setInterval(tick, 1000);  // keep progress and logs fresh even when mobile browsers stall EventSource delivery
  setInterval(async () => { try { S.info = await get("/api/info"); status(); } catch { /* server restarting */ } }, 15000);
}

function status() {
  const i = S.info;
  $("#status").innerHTML = [
    ["Model", i.llm_ok ? i.llm : "demo only", !i.llm_ok], ["Voice", i.tts], ["Publish", i.upload ? `${Math.max(0, i.quota_left)} of ${i.daily_limit} today` : "off", !i.upload],
  ].map(([k, v, off]) => `<dt>${k}</dt><dd class="${off ? "off" : ""}" title="${esc(v)}">${esc(v)}</dd>`).join("");
  const ib = $("#ibadge");
  ib.hidden = !i.ideas;
  ib.textContent = i.ideas;
}


let threeModulePromise;
async function loadThree() {
  if (!threeModulePromise) {
    threeModulePromise = import("https://cdn.jsdelivr.net/npm/three@0.180.0/build/three.module.js")
      .catch(() => import("https://unpkg.com/three@0.180.0/build/three.module.js"))
      .catch(error => { threeModulePromise = null; throw new Error("The 3D engine could not load. Check your internet connection and retry. " + error.message); });
  }
  return threeModulePromise;
}
let active3D = null;
function dispose3D() {
  if (!active3D) return;
  if (active3D.raf) cancelAnimationFrame(active3D.raf);
  active3D.scene?.traverse(object => {
    object.geometry?.dispose?.();
    const materials = Array.isArray(object.material) ? object.material : [object.material];
    materials.forEach(material => material?.dispose?.());
  });
  const canvas = active3D.renderer?.domElement;
  if (canvas) { canvas.onpointerdown = null; canvas.onpointermove = null; canvas.onpointerup = null; canvas.onpointercancel = null; canvas.onwheel = null; }
  active3D.renderer?.dispose?.();
  active3D = null;
}
async function view3D() {
  const main = $("#main");
  main.innerHTML = `${head("3d", "3D Studio", "Describe a scene. Gemini directs the build; Purffle constructs, animates and records it in the browser.")}
    <section class="card">
      ${sh("01", "Scene brief", "Gemini director")}
      <textarea id="3d-prompt" rows="3" maxlength="1200" placeholder="Example: A smartphone disassembles into its internal components. Start with a slow hero orbit, then separate the screen, battery, motherboard, cameras and speakers with clean labels.">${esc(store.get("3dPrompt", "Create a cinematic exploded-view animation of a modern smartphone, showing the screen, battery, motherboard, cameras, speakers and charging port separating cleanly with labels."))}</textarea>
      <div class="go-row"><p class="hint" id="3d-status">Uses the LLM provider already configured in Purffle. No second API key.</p><button class="btn rec" id="3d-build" type="button">✦ Generate scene plan</button></div>
    </section>
    <section class="card">
      ${sh("02", "3D viewport", "Drag to orbit · pinch/scroll to zoom")}
      <div class="three-stage"><canvas id="three-canvas" aria-label="Interactive 3D scene preview"></canvas><div class="three-overlay" id="three-overlay">Your 3D scene will appear here</div></div>
      <div class="go-row three-controls"><button class="btn" id="3d-play" type="button" disabled>Play animation</button><button class="btn" id="3d-record" type="button" disabled>Record 8-second video</button><span class="hint" id="3d-export-note">Generate a scene plan first.</span></div>
    </section>
    <section class="card"><${""}div id="3d-parts"><p class="hint">Scene components and animation instructions will appear here.</p></div></section>`;
  $("#3d-build").onclick = build3D;
  $("#3d-play").onclick = () => active3D?.play();
  $("#3d-record").onclick = record3D;
  try {
    const saved = store.get("3dPlan", "");
    if (saved) {
      const plan = JSON.parse(saved);
      if (Array.isArray(plan.objects) && plan.objects.length >= 2) mount3D(plan).catch(error => { $("#3d-status").textContent = error.message; });
    }
  } catch { store.set("3dPlan", ""); }
}
async function build3D() {
  const prompt = $("#3d-prompt").value.trim();
  if (!prompt) { toast("Describe the scene first.", "bad"); return; }
  store.set("3dPrompt", prompt);
  const button = $("#3d-build"), status = $("#3d-status");
  button.disabled = true; button.textContent = "Gemini is directing…"; status.textContent = "Turning your brief into objects, materials, camera moves and animation.";
  try {
    const data = await post("/api/3d/plan", { prompt });
    if (!data.plan || !Array.isArray(data.plan.objects)) throw new Error("The director returned an incomplete scene plan.");
    store.set("3dPlan", JSON.stringify(data.plan));
    await mount3D(data.plan);
    status.textContent = "Scene plan ready · " + (data.model || "configured AI") + " · " + data.plan.objects.length + " components";
    toast("3D scene built from the director's plan.", "ok");
  } catch (e) { status.textContent = e.message; toast(esc(e.message), "bad", 8500); }
  finally { button.disabled = false; button.textContent = "✦ Generate scene plan"; }
}
async function mount3D(plan) {
  const THREE = await loadThree();
  dispose3D();
  const canvas = $("#three-canvas"), overlay = $("#three-overlay");
  overlay.hidden = true;
  const scene = new THREE.Scene(); scene.background = new THREE.Color("#101820");
  scene.fog = new THREE.Fog("#101820", 9, 24);
  const camera = new THREE.PerspectiveCamera(38, 1, .1, 100); camera.position.set(5.5, 4.2, 8);
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: false, preserveDrawingBuffer: true });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.5)); renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFSoftShadowMap;
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  scene.add(new THREE.HemisphereLight(0xc8e5ff, 0x18202a, 2));
  const key = new THREE.DirectionalLight(0xffffff, 3.1); key.position.set(4, 8, 5); key.castShadow = true; scene.add(key);
  const rim = new THREE.PointLight(0x4aa9ff, 24, 18); rim.position.set(-5, 2, -4); scene.add(rim);
  const floor = new THREE.Mesh(new THREE.PlaneGeometry(30,30), new THREE.MeshStandardMaterial({color:"#101820", roughness:.9}));
  floor.rotation.x = -Math.PI/2; floor.position.y = -2.15; floor.receiveShadow = true; scene.add(floor);
  const grid = new THREE.GridHelper(20,40,0x29465a,0x1c2d3a); grid.position.y=-2.13; scene.add(grid);
  const group = new THREE.Group(); scene.add(group);
  const materials = {};
  const mat = color => { if (!materials[color]) materials[color] = new THREE.MeshStandardMaterial({color, metalness:.48, roughness:.32}); return materials[color]; };
  const parts = [];
  const shapeGeometry = (shape, d) => {
    const [x,y,z] = d.map(v => Math.max(.08, Math.min(5, Number(v)||1)));
    if (shape === "sphere") return new THREE.SphereGeometry(Math.max(x,y,z)/2,32,20);
    if (shape === "cylinder") return new THREE.CylinderGeometry(x/2,x/2,y,32);
    if (shape === "torus") return new THREE.TorusGeometry(x/2, Math.max(.04,z/5),12,48);
    if (shape === "cone") return new THREE.ConeGeometry(x/2,y,32);
    return new THREE.BoxGeometry(x,y,z);
  };
  for (const [index, item] of plan.objects.entries()) {
    const dims = Array.isArray(item.size) ? item.size : [1,1,1];
    const mesh = new THREE.Mesh(shapeGeometry(item.shape, dims), mat(/^#[0-9a-f]{6}$/i.test(item.color||"") ? item.color : "#8aa5bd"));
    mesh.position.set(...(item.position||[0,0,0]).map(v=>Math.max(-5,Math.min(5,Number.isFinite(Number(v))?Number(v):0))));
    mesh.castShadow = true; mesh.receiveShadow = true; mesh.userData.home = mesh.position.clone();
    const explode = Array.isArray(item.explode) && item.explode.length === 3 ? item.explode : [0,.5,0];
    mesh.userData.explode = new THREE.Vector3(...explode.map(v=>Math.max(-3,Math.min(3,Number.isFinite(Number(v))?Number(v):0))));
    mesh.userData.label = String(item.label || item.id || "Component").slice(0,48);
    group.add(mesh); parts.push(mesh);
    const edge = new THREE.LineSegments(new THREE.EdgesGeometry(mesh.geometry), new THREE.LineBasicMaterial({color:0xc5e7ff, transparent:true, opacity:.16}));
    mesh.add(edge);
  }
  // Product label tags stay readable as HTML overlays, rather than being baked into geometry.
  const labels = $("#3d-parts");
  labels.innerHTML = `<div class="three-parts">${parts.map((p,i)=>`<span><b>${String(i+1).padStart(2,"0")}</b> ${esc(p.userData.label)}</span>`).join("")}</div><p class="hint">Geometry is procedural and illustrative; it is not a verified engineering CAD model.</p>`;
  let frame=0, playing=false, startTime=0, cameraProgress=0, drag=false, px=0, py=0, yaw=.35, pitch=.28, zoom=1;
  const cameraMotion=["orbit","push_in","pull_out","pan_left","pan_right","static"].includes(plan.camera_motion)?plan.camera_motion:"orbit";
  let renderWidth=0,renderHeight=0;
  const resize=()=>{const w=Math.max(1,canvas.clientWidth),h=Math.max(1,canvas.clientHeight);if(w===renderWidth&&h===renderHeight)return;renderWidth=w;renderHeight=h;renderer.setSize(w,h,false);camera.aspect=w/h;camera.updateProjectionMatrix();};
  const positionCamera=progress=>{let r=9/zoom,x=Math.sin(yaw)*r,z=Math.cos(yaw)*r,y=Math.max(-.2,Math.min(1.5,Math.sin(pitch)*r*.55+2.4));if(progress>0){const e=progress*progress*(3-2*progress);if(cameraMotion==="orbit")x+=Math.sin(progress*Math.PI*2)*1.6;else if(cameraMotion==="push_in")r*=1-.22*e;else if(cameraMotion==="pull_out")r*=1+.28*e;else if(cameraMotion==="pan_left")x-=2*e;else if(cameraMotion==="pan_right")x+=2*e;if(cameraMotion==="push_in"||cameraMotion==="pull_out"){x=Math.sin(yaw)*r;z=Math.cos(yaw)*r;y=Math.max(-.2,Math.min(1.5,Math.sin(pitch)*r*.55+2.4));}}camera.position.set(x,y,z);camera.lookAt(0,0,0);};
  const render=now=>{if(!canvas.isConnected||!active3D)return;resize();let progress=cameraProgress;if(playing){progress=Math.min(1,(now-startTime)/6000);cameraProgress=progress;const eased=progress*progress*(3-2*progress);parts.forEach(p=>{const amount=Math.sin(eased*Math.PI/2);p.position.copy(p.userData.home).addScaledVector(p.userData.explode,amount);p.rotation.y=Math.sin(eased*Math.PI)*.16;});if(progress>=1)playing=false;}positionCamera(progress);renderer.render(scene,camera);active3D.raf=requestAnimationFrame(render);};
  canvas.onpointerdown=e=>{drag=true;px=e.clientX;py=e.clientY;canvas.setPointerCapture(e.pointerId);};
  canvas.onpointermove=e=>{if(!drag)return;yaw-=(e.clientX-px)*.008;pitch=Math.max(-.8,Math.min(1.1,pitch+(e.clientY-py)*.006));px=e.clientX;py=e.clientY;};
  canvas.onpointerup=()=>drag=false;canvas.onpointercancel=()=>drag=false;
  canvas.onwheel=e=>{e.preventDefault();zoom=Math.max(.55,Math.min(1.8,zoom*(e.deltaY>0?.92:1.08)));};
  active3D={renderer,scene,camera,parts,play(){parts.forEach(p=>{p.position.copy(p.userData.home);p.rotation.set(0,0,0);});frame=0;cameraProgress=0;playing=true;startTime=performance.now();},raf:0};
  $("#3d-play").disabled=false;$("#3d-record").disabled=false;$("#3d-export-note").textContent="Record a short WebM preview on this device.";
  render();
}
async function record3D() {
  if(!active3D) return;
  const canvas=$("#three-canvas"), button=$("#3d-record"), note=$("#3d-export-note");
  if(!canvas.captureStream || !window.MediaRecorder){toast("This browser does not support canvas video recording.", "bad");return;}
  const stream=canvas.captureStream(30), mime=["video/webm;codecs=vp9","video/webm;codecs=vp8","video/webm"].find(t=>MediaRecorder.isTypeSupported(t));
  if(!mime){toast("This browser cannot encode WebM video.", "bad");return;}
  const chunks=[];let recorder;
  try{recorder=new MediaRecorder(stream,{mimeType:mime,videoBitsPerSecond:5000000});}
  catch(e){toast(esc(e.message),"bad");return;}
  button.disabled=true;button.textContent="Recording…";note.textContent="Animating and recording 8 seconds…";
  recorder.ondataavailable=e=>{if(e.data.size)chunks.push(e.data);};
  recorder.onerror=()=>{stream.getTracks().forEach(t=>t.stop());button.disabled=false;button.textContent="Record 8-second video";note.textContent="Recording failed.";toast("The browser could not finish recording this preview.","bad");};
  recorder.onstop=()=>{const blob=new Blob(chunks,{type:mime}),url=URL.createObjectURL(blob),a=document.createElement("a");a.href=url;a.download="purffle-3d-scene.webm";a.click();setTimeout(()=>URL.revokeObjectURL(url),30000);stream.getTracks().forEach(t=>t.stop());button.disabled=false;button.textContent="Record 8-second video";note.textContent="WebM saved by your browser · "+(blob.size/1048576).toFixed(1)+" MB";};
  active3D.play();recorder.start(250);setTimeout(()=>{if(recorder.state==="recording")recorder.stop();},8000);
}

const VIEWS = { "3d": view3D, create: viewCreate, library: viewLibrary, queue: viewQueue, ideas: viewIdeas, clip: viewClip, channel: viewChannel, growth: viewGrowth, learning: viewLearning, system: viewSystem };
function initStudioMotion() {
  const main = $("#main");
  if (!main || !("IntersectionObserver" in window) || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const seen = new WeakSet();
  const reveal = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      entry.target.classList.add("motion-in");
      reveal.unobserve(entry.target);
    }
  }, { root: null, rootMargin: "0px 0px -7% 0px", threshold: 0.04 });
  const scan = () => {
    main.querySelectorAll(".page-head, .card, .banner, .empty, .job, .kpi").forEach(el => {
      if (seen.has(el)) return;
      seen.add(el);
      el.classList.add("motion-reveal");
      reveal.observe(el);
    });
  };
  new MutationObserver(() => requestAnimationFrame(scan)).observe(main, { childList: true, subtree: true });
  scan();
}
// Route changes are deliberately independent from decorative transitions.

function route(nextView) {
  const main = $("#main");
  const raw = nextView || (location.hash || "#create").slice(1).split("/")[0];
  const view = VIEWS[raw] ? raw : "create";
  if (view === S.view && main.childElementCount) return;
  if (S.view === "3d" && view !== "3d") dispose3D();
  S.view = view;
  $$("#nav a").forEach(a => a.classList.toggle("active", a.dataset.view === S.view));
  main.classList.remove("route-glass", "route-instant");
  main.innerHTML = "";
  try {
    VIEWS[S.view]();
  } catch (error) {
    console.error("Purffle route render failed:", error);
    main.innerHTML = empty("VIEW ERROR", "This section couldn't be displayed", esc(error?.message || error));
  }
  main.focus({ preventScroll: true });
  window.scrollTo(window.scrollX, 0);
}

document.addEventListener("click", event => {
  const link = event.target.closest("#nav a[data-view]");
  if (!link) return;
  const view = link.dataset.view;
  if (!VIEWS[view]) return;
  event.preventDefault();
  const origin = { x: event.clientX || link.getBoundingClientRect().left + link.offsetWidth/2,
                   y: event.clientY || link.getBoundingClientRect().top + link.offsetHeight/2 };
  if (location.hash !== "#" + view) history.pushState(null,"","#"+view);
  route(view);
}, true);
window.addEventListener("hashchange", () => route());
window.addEventListener("popstate", () => route());

// ------------------------------------------------------------------ jobs: live stream, polling as fallback
// While the server is unreachable (stopped, restarting), retry less and less often, up to every 30 s.
const backoff = n => Math.min(30000, 1500 * 2 ** Math.min(n, 5));

function connectEvents() {
  if (!window.EventSource) return;
  const es = new EventSource("/api/events");
  es.addEventListener("jobs", e => {
    S.live = true;
    S.esFails = 0;
    let jobs;
    try { jobs = JSON.parse(e.data); } catch { return; }
    applyJobs(jobs);
  });
  es.onerror = () => {  // polling covers the gap; reconnect ourselves so a dead server isn't hammered
    S.live = false;
    es.close();
    S.esFails = (S.esFails || 0) + 1;
    setTimeout(connectEvents, backoff(S.esFails));
  };
}

async function tick() {
  if (Date.now() < (S.retryAt || 0)) return;
  let jobs;
  try {
    jobs = await get("/api/jobs");
    S.fails = 0;
    S.retryAt = 0;
  } catch {
    S.fails = (S.fails || 0) + 1;
    S.retryAt = Date.now() + backoff(S.fails);
    return;
  }
  applyJobs(jobs);
}

function applyJobs(jobs) {
  S.jobs = jobs;
  const active = jobs.filter(j => j.status === "running" || j.status === "queued").length;
  const qb = $("#qbadge");
  qb.hidden = !active;
  qb.textContent = active;
  for (const j of jobs) {
    const before = S.seen.get(j.id);
    S.seen.set(j.id, j.status);
    if (before && before !== j.status && ["done", "failed"].includes(j.status)) finished(j);
  }
  // A draft that finished while this page was closed or reloading still belongs in the editor.
  const cj = currentCreateJob();
  if (cj && cj.kind === "draft" && cj.status === "done" && !S.createJob.loaded) finished(cj);
  if (S.view === "queue") updateQueueLive();
  if (S.view === "create") drawLive();
}

function finished(j) {
  const r = j.result || {};
  if (j.kind === "draft" && j.status === "done" && currentCreateJob() === j) {
    if (S.createJob.loaded) return;
    S.createJob.loaded = true;
    store.set("createJob", S.createJob);
    S.draft = r.script;
    saveDraft();
    toast("Script ready — read it, edit anything, then render.", "ok");
    if (S.view === "create") drawSide();
    return;
  }
  if (j.status === "failed") {
    toast(`<b>${esc(j.label)}</b><br>${esc((r.error || j.message || "failed").slice(0, 220))}`, "bad", 9000);
  } else if (j.kind === "make" || j.kind === "clip") {
    const id = r.id || (r.clips && r.clips.find(c => c.ok) || {}).id;
    toast(`<b>${esc(r.title || j.label)}</b> is ready. ${id ? `<a href="#library" data-open="${id}">Watch it</a>` : ""}`, "ok", 9000);
  } else if (j.kind === "plan") {
    toast(`${r.ideas} new idea(s) in the queue.`, "ok");
    if (S.view === "ideas") viewIdeas();
  } else if (j.kind === "upload") {
    toast(`Upload: ${esc(r.status)}`, r.status === "failed" ? "bad" : "ok");
  } else if (j.kind === "stats") {
    toast(`Stats refreshed for ${r.updated} video(s).`, "ok");
    if (S.view === "channel") viewChannel();
  }
  get("/api/info").then(i => { S.info = i; status(); }).catch(() => {});
  if (S.view === "library") drawLibrary();
  if (S.view === "create") drawSide();
}

document.addEventListener("click", e => {
  const auto = e.target.closest("[data-auto-next]");
  if (auto) { e.preventDefault(); startAutoCreator(); return; }
  const history = e.target.closest("[data-job-history]");
  if (history) { e.preventDefault(); openJobHistory(); return; }
  const o = e.target.closest("[data-open]");
  if (o) { e.preventDefault(); if (S.view !== "library") location.hash = "#library"; openVideo(+o.dataset.open); }
});

// ------------------------------------------------------------------ CREATE
function payload(extra = {}) {
  const f = S.form;
  const p = {
    style: f.style || "auto", language: f.language, duration: f.duration, aspect: f.aspect, resolution_quality: f.resolution_quality === "4k" ? "4k" : "1080p",
    caption_style: f.caption_style, caption_position: f.caption_position, grade: f.grade, transition: f.transition,
    tts: f.tts, voice: f.voice, voice_b: f.voice_b, provider: f.provider, model: f.model, review: f.review,
    also_langs: f.also_langs, music: f.music, upload: f.upload && S.info.upload && !f.offline,
    privacy: store.get("publishPrivacy", "private") === "public" ? "public" : "private", offline: f.offline,
    visual_mode: f.visual_mode || "match", visuals: f.visuals, background: f.background || "", layout: f.layout, sfx: f.sfx !== false,
    emphasis: f.emphasis !== false, emoji: f.emoji !== false, mature_tone: f.mature_tone === true,
  };
  if (f.mode === "topic") p.topic = f.topic.trim();
  if (f.creative_brief && f.creative_brief.trim()) p.creative_brief = f.creative_brief.trim().slice(0, 1000);
  if (f.mode === "url") p.url = f.url.trim();
  if (f.mode === "queue") p.source = "queue";
  return Object.assign(p, extra);
}

async function startMake(extra = {}) {
  const f = S.form;
  if (f.style === "longform" && f.offline) return toast("Long-form Creator needs a configured AI model; demo mode cannot write a complete long video.", "bad");
  if (f.mode === "url" && !f.url.trim() && !extra.script) return toast("Paste the address of a web page first.", "bad");
  try {
    const { job } = await post("/api/make", payload(extra));
    S.createJob = { id: job, kind: "make", session: TOKEN };
    store.set("createJob", S.createJob);
    S.seen.set(job, "queued");
    toast(extra.script ? "Rendering your script…" : "Making your video…", "info", 3000);
    drawSide();
    tick();
  } catch (e) { toast(esc(e.message), "bad"); }
}
async function startDraft() {
  const f = S.form;
  if (f.offline) return toast("Drafting needs an AI model. Turn off demo mode (and add a key in .env).", "bad");
  if (f.mode === "url" && !f.url.trim()) return toast("Paste the address of a web page first.", "bad");
  try {
    const { job } = await post("/api/draft", payload());
    S.createJob = { id: job, kind: "draft", session: TOKEN };
    store.set("createJob", S.createJob);
    S.seen.set(job, "queued");
    drawSide();
    tick();
  } catch (e) { toast(esc(e.message), "bad"); }
}

function viewCreate() {
  const i = S.info, f = S.form;
  $("#main").innerHTML = `
  ${head("create", "New Short", "Write the brief, then draft the script to read and edit it, or go straight to the render.")}
  ${i.llm_ok ? "" : `<div class="banner">${I.info}<p><b>No AI model is set up yet.</b> Demo mode renders a sample video with no keys. Add one API key (or run Ollama) in <span class="mono">.env</span> to write real scripts. <a href="#system">Check the setup</a></p></div>`}
  <div class="create"><div id="form"></div><div class="sticky" id="side"></div></div>`;
  drawForm();
  drawSide();
}

function drawForm() {
  const f = S.form, o = S.options;
  const langs = Object.entries(o.languages);
  const provs = [["", "Default (.env)"], ...o.providers.map(p => [p.name, `${p.label}${p.ready ? "" : " — no key"}`])];
  const multi = MULTI.has(f.style);
  $("#form").innerHTML = `
  <section class="card">
    ${sh("01", "What is it about?")}
    <div class="src-tabs">${seg("mode", [["topic", "Topic"], ["url", "Web page"], ["queue", "Idea queue"], ["auto", "Surprise me"]], f.mode)}</div>
    <div class="create-auto-row"><div><b>Auto Creator</b><p class="hint">Let Purffle choose a fresh topic and rotate through different video styles — not just facts.</p></div><label class="field auto-privacy"><span>Upload visibility</span><select id="auto-privacy"><option value="private">Private</option><option value="public">Public</option></select></label><button class="btn primary" type="button" data-auto-next>${I.spark} Choose & make next</button></div>
    ${f.mode === "topic" ? `<div class="field big"><div class="clearable-input"><input type="text" data-f="topic" value="${esc(f.topic)}" placeholder="Why octopuses have three hearts" aria-label="Topic"><button class="clear-field" type="button" data-clear-field="topic" aria-label="Clear topic" title="Clear topic">×</button></div><p class="hint">Broad or specific: the AI finds the surprising angle, using what people actually search for.</p></div>`
    : f.mode === "url" ? `<div class="field big"><input type="url" data-f="url" value="${esc(f.url)}" placeholder="https://… an article, a blog post or a Reddit post" aria-label="Web page"><p class="hint">The page's text becomes the script's source material.</p></div>`
    : f.mode === "queue" ? `<p class="hint">Uses the oldest idea in your queue (${i_ideas()} waiting). Plan more on the <a href="#ideas">Ideas</a> page.</p>`
    : `<p class="hint">Picks a fresh topic from your niches and topic sources in .env.</p>`}
    <div class="field"><label>Creative direction <span class="hint">(optional)</span></label><div class="clearable-input clearable-textarea"><textarea data-f="creative_brief" rows="3" maxlength="1000" placeholder="e.g. Open with a cinematic scene, build a mystery, use real close-up footage and a map, avoid listicle pacing.">${esc(f.creative_brief || "")}</textarea><button class="clear-field" type="button" data-clear-field="creative_brief" aria-label="Clear creative direction" title="Clear creative direction">×</button></div><p class="hint">Steers the story, pacing and visual approach for this video. Leave blank for the AI to decide.</p></div>
  </section>

  <section class="card">
    ${sh("02", "Format", `${FORMATS.length} kinds`)}
    <div class="formats">${FORMATS.map(([k, name, blurb, isNew]) =>
      `<button type="button" class="fmt" data-seg="style" data-v="${k}" aria-pressed="${f.style === k}"><span class="g">${G[k] || G.auto}</span><b>${name}${isNew ? '<span class="new">new</span>' : ""}</b><span>${blurb}</span></button>`).join("")}</div>
    ${f.style === "auto" ? `<div class="field hybrid-mix-field"><label>Hybrid approach <span class="hint">(optional blend)</span></label>${sel("hybrid_mix", [
      ["balanced", "Balanced blend · Purffle chooses what fits"],
      ["story_facts", "Story + surprising facts"],
      ["myth_explainer", "Myth-busting + clear explanation"],
      ["quiz_reveal", "Quick quiz + satisfying reveal"],
      ["cinematic", "Cinematic story + character moments"],
      ["fast_list", "Fast countdown + punchy facts"]
    ], f.hybrid_mix || "balanced")}<p class="hint">Guides the Main Hybrid structure. You can still add your own creative direction above.</p></div>` : ""}
  </section>

  <section class="card">
    ${sh("03", "Shape and voice")}
    <div class="grid2">
      <div class="field"><label>Language</label>${sel("language", langs.map(([c, n]) => [c, `${n} (${c})`]), f.language)}</div>
      <div class="field"><label>Length</label><div class="range-row"><button class="btn ghost sm" type="button" data-duration-step="-1" aria-label="Decrease length">−</button><input type="range" min="${f.style === "longform" ? 360 : 15}" max="${f.style === "longform" ? 600 : f.style === "fantasy" ? 300 : 170}" step="5" data-f="duration" value="${f.duration}" aria-label="Length in seconds"><button class="btn ghost sm" type="button" data-duration-step="1" aria-label="Increase length">+</button><output id="dur-out">${f.duration >= 60 ? Math.floor(f.duration/60) + "m " + (f.duration%60 ? f.duration%60 + "s" : "") : f.duration+"s"}</output></div></div>
    </div>
    <div class="field"><label>Aspect</label>${seg("aspect", [["9:16", '<i class="shape s916"></i>9:16 Short'], ["16:9", '<i class="shape s169"></i>16:9 YouTube'], ["1:1", '<i class="shape s11"></i>1:1 Square'], ["4:5", '<i class="shape s45"></i>4:5 Feed'], ["2:3", '<i class="shape s23"></i>2:3 Portrait'], ["3:2", '<i class="shape s32"></i>3:2 Photo'], ["3:4", '<i class="shape s34"></i>3:4 Portrait'], ["21:9", '<i class="shape s219"></i>21:9 Cinema']], f.aspect)}</div>
    <div class="field"><label>Export resolution</label>${sel("resolution_quality", [["1080p", "1080p · Standard"], ["4k", "4K · Ultra HD"]], f.resolution_quality || "1080p")}<p class="hint">4K renders at four times the pixels of 1080p. Larger files and slower renders.</p></div>
    <label class="switch"><input type="checkbox" data-f="mature_tone"${f.mature_tone ? " checked" : ""}><span>Dark & mature themes<small>Optional psychological horror, crime, dark comedy, strong language and non-graphic intensity. Only this video becomes private-only; your publishing settings for other videos stay unchanged.</small></span></label>
    <div class="grid2">
      <div class="field"><label>Voice engine</label>${sel("tts", o.tts.map(t => [t, { edge: "Microsoft neural (free)", openai: "OpenAI", elevenlabs: "ElevenLabs", kokoro: "Kokoro (local)", coqui: "Coqui (local)", system: "System voice" }[t] || t]), f.tts)}</div>
      <div class="field"><label>${multi ? "Voice A" : "Voice"}</label><input type="text" data-f="voice" list="voices" value="${esc(f.voice)}" placeholder="automatic for the language"></div>
    </div>
    ${multi ? `<div class="field"><label>Voice B (second speaker)</label><input type="text" data-f="voice_b" list="voices" value="${esc(f.voice_b)}" placeholder="automatic contrasting voice"></div>` : ""}
    <datalist id="voices"></datalist>
    <p class="hint" id="tts-status" role="status">Checking voice engine availability…</p>
  </section>

  <details class="card advanced-card">
    <summary class="advanced-summary">${sh("04", "Look and sound", "Visuals, captions and audio")}<span class="chevron">${I.arrow}</span></summary>
    <div class="advanced-content">
    <div class="field"><label>Visual vibe</label>${sel("look_preset", [
      ["balanced", "Balanced hybrid · Recommended"],
      ["cinematic", "Cinematic · Moody, smoother transitions"],
      ["punchy", "Punchy · Bright, fast and energetic"],
      ["minimal", "Minimal · Clean captions, fewer effects"]
    ], f.look_preset || "balanced")}<p class="hint">A starting point for the visual and audio settings below. You can fine-tune every option.</p></div>
    <div class="swatches">${o.caption_styles.map(c => `<button type="button" class="sw" data-seg="caption_style" data-v="${c}" aria-pressed="${f.caption_style === c}">${capSample(c)}<small>${c}</small></button>`).join("")}</div>
    <div class="field"><label>Caption position</label>${seg("caption_position", [["upper", "Top"], ["center", "Middle"], ["lower", "Lower third"], ["bottom", "Bottom safe"]], f.caption_position)}</div>
    <div class="grid2">
      <div class="field"><label>Colour grade</label>${sel("grade", [["random", "Auto · adaptive grade"], ...o.grades.map(g => [g, g])], f.grade || "random")}</div>
      <div class="field"><label>Transitions</label>${sel("transition", [["random", "Auto · varied transitions"], ...o.transitions.filter(t => t !== "random").map(t => [t, t])], f.transition || "random")}</div>
    </div>
    <div class="field"><label>Scene visuals mode</label>${sel("visual_mode", [["match", "Match each scene (recommended)"], ["ai", "AI-generated scenes (AI sources first)"], ["local", "My media first"], ["mixed", "Mixed: stock first, AI fallback"]], f.visual_mode || "match")}</div>
<div class="field"><label>Footage & images</label><div class="checks-inline">${o.visuals.filter(v => v !== "cloudflare").map(v => `<label><input type="checkbox" data-visual="${v}"${(f.visuals || []).includes(v) ? " checked" : ""}>${{ pexels: "Pexels", pixabay: "Pixabay", commons: "Wikimedia Commons", local: "My media folder", pollinations: "AI images (Pollinations, key required)", "openai-images": "OpenAI images" }[v] || v}</label>`).join("")}</div></div>
    ${f.style === "fantasy" ? '<p class="hint">Character Film generates separate AI keyframes for its camera shots, then animates each image with controlled camera movement and scene transitions. It requires a configured AI image provider. True mouth/phoneme lip-sync is not included yet.</p>' : ""}
    <div class="field"><label>Background video</label>${(o.backgrounds || []).length
      ? sel("background", [["", "None: footage for every scene"], ...o.backgrounds.map(b => [b.path, b.name])], f.background)
      : `<p class="hint">Put gameplay or other videos you may reuse in <span class="mono">media/backgrounds/</span> (or set BACKGROUND_VIDEO) to play one under stories.</p>`}</div>
    ${f.background ? `<div class="field"><label>Layout</label>${seg("layout", [["full", "Full screen"], ["split", "Split: footage on top"]], f.layout)}</div>` : ""}
    <div class="grid2">
      <label class="switch"><input type="checkbox" data-f="music"${f.music ? " checked" : ""}><span>Background music<small>From your music folder, ducked under the voice</small></span></label>
      <label class="switch"><input type="checkbox" data-f="sfx"${f.sfx !== false ? " checked" : ""}><span>Sound effects<small>Whoosh on scene changes, pop per message</small></span></label>
    </div>
    <div class="grid2">
      <label class="switch"><input type="checkbox" data-f="emphasis"${f.emphasis !== false ? " checked" : ""}><span>Highlight key words<small>Numbers and the words that matter, in colour</small></span></label>
      <label class="switch"><input type="checkbox" data-f="emoji"${f.emoji !== false ? " checked" : ""}><span>Emoji<small>One per scene pops up above the captions</small></span></label>
    </div>
  </details>

  <details class="card advanced-card">
    <summary class="advanced-summary">${sh("05", "Model and publishing", "AI, review and upload")}<span class="chevron">${I.arrow}</span></summary>
    <div class="advanced-content">
    <div class="grid2">
      <div class="field"><label>AI model provider</label>${sel("provider", provs, f.provider)}</div>
      <div class="field"><label>Model</label><input type="text" data-f="model" value="${esc(f.model)}" placeholder="provider default"></div>
    </div>
    <div class="field"><label>Script Doctor</label>${seg("review", [["off", "Off"], ["score", "Score only"], ["rewrite", "Score & rewrite"]], f.review)}<p class="hint">A second AI pass grades the hook and pacing, then rewrites weak lines.</p></div>
    <div class="field"><label>Also make it in</label><input type="text" data-f="also_langs" value="${esc(f.also_langs)}" placeholder="e.g. es, hi, pt — translated copies, same footage"></div>
    <div class="grid2">
      <label class="switch"><input type="checkbox" data-f="offline"${f.offline ? " checked" : ""}><span>Demo mode<small>No keys: sample script, generated backgrounds</small></span></label>
    </div>
  </details>

  <div class="go-row publish-row">
    <button class="btn" id="draft-btn" type="button">${I.pen}Draft the script first</button>
    <div class="publish-controls">
      <label class="switch publish-switch"><input type="checkbox" data-f="upload"${f.upload ? " checked" : ""}${S.info.upload && !f.mature_tone ? "" : " disabled"}><span>Publish after render<small>${f.mature_tone ? "Disabled for dark & mature projects" : S.info.upload ? publishTo() : "Publishing disabled in .env"}</small></span></label>
    </div>
    <button class="btn rec" id="make-btn" type="button"><span class="dot"></span>Create video<kbd>${/Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl"} ↵</kbd></button>
  </div>`;
  const visibility = $("#auto-privacy");
  if (visibility) { visibility.value = store.get("publishPrivacy", "private"); visibility.onchange = () => store.set("publishPrivacy", visibility.value === "public" ? "public" : "private"); }
  bindForm();
  loadVoices();
}
const i_ideas = () => S.info.ideas || 0;

function capSample(style, position = "") {
  const at = position === "upper" ? " at-upper" : position === "lower" ? " at-lower" : "";
  if (style === "karaoke") return `<span class="cap karaoke${at}"><u>THREE</u> <i>HEARTS</i></span>`;
  return `<span class="cap ${style}${at}">THREE <i>HEARTS</i></span>`;
}

function bindForm() {
  const root = $("#form");
  root.addEventListener("click", e => {
    const clear = e.target.closest("[data-clear-field]");
    if (clear) {
      const key = clear.dataset.clearField;
      const field = $(`[data-f="${key}"]`, root);
      if (field) {
        field.value = "";
        S.form[key] = "";
        saveForm();
        field.focus();
      }
      return;
    }
    const step = e.target.closest("[data-duration-step]");
    if (step) {
      const slider = $('[data-f="duration"]', root);
      // Buttons always move exactly one second; slider itself snaps in five-second steps.
      const current = Number(S.form.duration ?? slider.value);
      const delta = step.dataset.durationStep === "-1" ? -1 : 1;
      const durationMax = S.form.style === "longform" ? 600 : S.form.style === "fantasy" ? 300 : 170;
      const durationMin = S.form.style === "longform" ? 360 : 15;
      const next = Math.max(durationMin, Math.min(durationMax, current + delta));
      S.form.duration = next;
      slider.value = String(next);
      const out = $("#dur-out");
      out.textContent = S.form.duration >= 60 ? Math.floor(S.form.duration/60) + "m " + (S.form.duration%60 ? S.form.duration%60 + "s" : "") : S.form.duration + "s";
      saveForm();
      return;
    }
    const b = e.target.closest("[data-seg]");
    if (!b) return;
    const k = b.dataset.seg, v = b.dataset.v;
    const previousStyle = S.form.style;
    const multiBefore = MULTI.has(previousStyle);
    S.form[k] = v;
    saveForm();
    if (k === "style" && v === "longform") {
      S.form.duration = Math.max(360, Math.min(600, Number(S.form.duration) >= 360 ? Number(S.form.duration) : 420));
      S.form.aspect = "16:9";
      saveForm();
      return drawForm();
    }
    if (k === "style" && previousStyle === "longform" && v !== "longform") {
      S.form.duration = 40;
      S.form.aspect = "9:16";
      saveForm();
      return drawForm();
    }
    if (k === "mode" || (k === "style" && MULTI.has(v) !== multiBefore)) return drawForm();
    $$(`[data-seg="${k}"]`, root).forEach(x => x.setAttribute("aria-pressed", String(x.dataset.v === v)));
    if (k === "caption_style" || k === "aspect" || k === "caption_position") drawSide();
  });
  root.addEventListener("input", e => {
    const el = e.target;
    if (el.dataset.visual) {
      S.form.visuals = $$("[data-visual]", root).filter(x => x.checked).map(x => x.dataset.visual);
    } else if (el.dataset.f) {
      if (el.dataset.f === "hybrid_mix") {
        const guidance = {
          balanced: "",
          story_facts: "Blend a relatable story with surprising, accurate factual reveals. Facts should advance the story rather than interrupt it.",
          myth_explainer: "Blend a common myth with a clear, evidence-led explanation and memorable payoff. Avoid a dry listicle structure.",
          quiz_reveal: "Blend a quick curiosity question with escalating clues and a satisfying, accurate reveal.",
          cinematic: "Use cinematic storytelling, character moments and visual continuity, weaving relevant facts naturally into the plot.",
          fast_list: "Blend countdown pacing with punchy, accurate facts. Make each beat lead naturally into the next."
        };
        const prior = String(S.form.creative_brief || "").replace(/\n?\[Purffle hybrid approach: [^\]]+\]\n?/g, "").trim();
        const guidanceText = guidance[el.value] || "";
        S.form.creative_brief = (guidanceText ? "[Purffle hybrid approach: " + guidanceText + "]\n" : "") + prior;
        S.form.hybrid_mix = el.value;
        saveForm();
        return drawForm();
      }
      if (el.dataset.f === "look_preset") {
        const presets = {
          balanced: { grade: "random", transition: "random", visual_mode: "match", music: true, sfx: true, emphasis: true, emoji: true },
          cinematic: { grade: "cinematic", transition: "dissolve", visual_mode: "match", music: true, sfx: true, emphasis: true, emoji: false },
          punchy: { grade: "vivid", transition: "random", visual_mode: "match", music: true, sfx: true, emphasis: true, emoji: true },
          minimal: { grade: "none", transition: "fade", visual_mode: "match", music: false, sfx: false, emphasis: true, emoji: false }
        };
        S.form.look_preset = el.value;
        Object.assign(S.form, presets[el.value] || presets.balanced);
        saveForm();
        return drawForm();
      }
      if (el.dataset.f === "duration" && el.type === "range") {
        // Slider drags snap to five-second increments; +/- buttons set exact seconds.
        const durationMax = S.form.style === "longform" ? 600 : S.form.style === "fantasy" ? 300 : 170;
        const durationMin = S.form.style === "longform" ? 360 : 15;
        el.value = Math.max(durationMin, Math.min(durationMax, Math.round(+el.value / 5) * 5));
      }
      S.form[el.dataset.f] = el.type === "checkbox" ? el.checked : el.type === "range" ? +el.value : el.value;
      if (el.dataset.f === "duration") $("#dur-out").textContent = +el.value >= 60 ? Math.floor(+el.value/60) + "m " + (+el.value%60 ? (+el.value%60) + "s" : "") : el.value + "s";
      if (el.dataset.f === "language" || el.dataset.f === "tts") loadVoices();
      if (el.dataset.f === "mature_tone") {
        if (el.checked) {
          // Preserve the user's publish choice for ordinary videos; only this job is private-only.
          S.form.upload_before_mature = S.form.upload === true;
          S.form.upload = false;
        } else {
          S.form.upload = S.form.upload_before_mature === true;
          delete S.form.upload_before_mature;
        }
        saveForm();
        return drawForm();
      }
      if (el.dataset.f === "upload") { saveForm(); return drawForm(); }
      if (el.dataset.f === "background") { saveForm(); return drawForm(); }
    }
    saveForm();
  });
  $("#make-btn").onclick = () => startMake();
  $("#draft-btn").onclick = startDraft;
}

async function loadVoices() {
  const f = S.form, engine = S.form.tts, language = S.form.language, dl = $("#voices"), status = $("#tts-status");
  if (!dl) return;
  if (status) {
    try {
      const state = await get("/api/tts/status");
      if (S.form.tts === engine && status.isConnected) {
        const current = state.engines?.[engine];
        if (!state.ready) {
          const install = current && !current.installed ? ` · Install with: ${current.install_command}` : (state.credential_ready === false ? " · Add the required API key in .env." : "");
          status.textContent = `${engine} is not ready${install}`;
        } else if (["kokoro", "coqui"].includes(engine) && !state.model_cache_present) {
          status.textContent = `${engine} is ready. Model weights download automatically on first use into ${state.model_cache_dir}.`;
        } else {
          status.textContent = `${engine} is available. ${state.model ? "Model: " + state.model : ""}`;
        }
      }
    } catch (e) { if (status) status.textContent = "Voice readiness could not be checked; generation will report any missing dependency."; }
  }
  if (engine !== "edge") { dl.innerHTML = ""; return; }
  const lang = language;
  if (!S.voices[lang]) {
    try { S.voices[lang] = await get("/api/voices?lang=" + encodeURIComponent(lang)); } catch { S.voices[lang] = []; }
  }
  if (S.form.language === lang && S.form.tts === "edge" && $("#voices")) {
    $("#voices").innerHTML = S.voices[lang].map(v => `<option value="${esc(v.name)}">${esc(v.gender)} · ${esc(v.locale)}</option>`).join("");
  }
}

function currentCreateJob() {
  // Job ids restart with the server, so a job remembered from an earlier session is not this one.
  if (!S.createJob || S.createJob.session !== TOKEN) return null;
  return S.jobs.find(j => j.id === S.createJob.id) || null;
}

function drawSide() {
  const side = $("#side");
  if (!side) return;
  side.innerHTML = `<div id="live"></div><div id="editor"></div>`;
  drawLive();
  drawEditor();
}

function drawLive() {
  const box = $("#live");
  if (!box) return;
  const j = currentCreateJob();
  if (!j || (j.status === "done" && j.kind === "draft") || j.status === "cancelled") { box.innerHTML = ""; return; }
  const r = j.result || {};
  const idx = STAGES.findIndex(([k]) => k === j.stage);
  const running = j.status === "running" || j.status === "queued";
  const name = j.status === "queued" ? "Waiting for the previous job" : j.status === "failed" ? "Failed"
    : j.status === "done" ? "Finished" : (STAGES[idx] || [0, "Starting"])[1];
  const sig = `${j.id}:${j.status}:${j.stage}`;
  if (box.dataset.sig === sig && j.status === "running" && $("#live-pct", box)) {  // just the moving parts
    $("#live-pct", box).textContent = progressText(j);
    $("#live-msg", box).textContent = j.message || "";
    $("#live-bar", box).style.width = Math.min(100, j.pct) + "%";
    $("#live-log", box).textContent = j.log.slice(-8).join("\n");
    return;
  }
  box.dataset.sig = sig;
  box.innerHTML = `<section class="card live ${j.status}">
    <div class="lhead"><span class="status-pill ${j.status}">${j.kind === "draft" ? "Drafting" : "Making"} · ${j.status}</span>
      <span class="actions push">${running ? `<button class="btn ghost sm" data-cancel="${j.id}" type="button">Cancel</button>` : ""}
      ${!running ? `<button class="btn ghost sm" id="live-close" type="button" aria-label="Dismiss">${I.x}</button>` : ""}</span></div>
    <h3>${esc(r.title || j.label)}</h3>
    ${running ? `<div class="timeline" data-n="${STAGES.length}">${STAGES.map(([k, label], n) => `<span class="${n < idx ? "done" : n === idx ? "now" : ""}" title="${label}">${label}</span>`).join("")}</div>
      <div class="stage-name"><b>${esc(name)}</b><span id="live-pct">${esc(progressText(j))}</span></div>
      <div class="pbar"><i id="live-bar" data-w="${j.pct}"></i></div>
      <p class="hint" id="live-msg">${esc(j.message || "")}</p>` : ""}
    ${j.status === "done" && r.id ? `<div class="actions"><button class="btn primary sm" type="button" data-open="${r.id}">${I.play}Watch</button>
      ${r.score != null ? `<span class="chip ${r.score >= 75 ? "ok" : r.score >= 55 ? "accent" : "bad"}">Script quality score ${r.score}</span>` : ""}
      <span class="chip">${esc(r.status)}</span>${(r.variants || []).map(v => `<span class="chip ${v.ok ? "ok" : "bad"}">${esc(v.language)} ${v.ok ? "✓" : "✗"}</span>`).join("")}</div>` : ""}
    ${j.status === "failed" ? `<div class="err">${esc(r.error || j.message)}</div>` : ""}
    ${running ? `<pre class="log" id="live-log">${esc(j.log.slice(-8).join("\n"))}</pre>` : ""}
  </section>`;
  paint(box);
  const c = $("#live-close");
  if (c) c.onclick = () => { S.createJob = null; store.set("createJob", null); drawSide(); };
  const x = $("[data-cancel]", box);
  if (x) x.onclick = async () => {
    x.disabled = true;
    x.textContent = "Cancelling…";
    try {
      await post("/api/jobs/" + x.dataset.cancel + "/cancel");
      toast("Cancellation requested — active work is being stopped.", "info", 3500);
      await tick();
    } catch (e) {
      x.disabled = false;
      x.textContent = "Cancel";
      toast(esc(e.message), "bad");
    }
  };
}

function progressText(j) {
  if (j.status !== "running") return j.message || "";
  return `${j.pct}%` + (j.eta != null ? ` · about ${fmtSec(Math.max(1, j.eta))} left` : "");
}

const RUBRIC = [["hook", "Hook"], ["curiosity", "Curiosity"], ["pacing", "Pacing"], ["specificity", "Specifics"], ["payoff", "Payoff"], ["accuracy", "Accuracy"]];
function rubricHtml(r) {
  if (!r || !RUBRIC.some(([k]) => r[k] != null)) return "";
  return `<div class="rubric">${RUBRIC.filter(([k]) => r[k] != null).map(([k, label]) =>
    `<div><span>${label}</span><span class="bar"><i data-w="${r[k] * 10}"></i></span><b>${r[k]}</b></div>`).join("")}</div>`;
}

function drawEditor() {
  const box = $("#editor");
  if (!box) return;
  const d = S.draft, f = S.form;
  const j = currentCreateJob();
  if (!d) {
    if (j && (j.status === "running" || j.status === "queued")) { box.innerHTML = ""; return; }
    const shape = { "9:16": "s916", "16:9": "s169", "1:1": "s11", "4:5": "s45", "2:3": "s23", "3:2": "s32", "3:4": "s34", "21:9": "s219" }[f.aspect] || "s916";
    const res = { "9:16": "1080×1920", "16:9": "1920×1080", "1:1": "1080×1080", "4:5": "1080×1350", "2:3": "1080×1620", "3:2": "1620×1080", "3:4": "1080×1440", "21:9": "1920×823" }[f.aspect] || "";
    box.innerHTML = `<div class="monitor" aria-label="Preview">
      <div class="mhead"><span>Program monitor</span><span class="rec">Preview</span></div>
      <div class="frame ${shape}"><div class="bar"></div><div class="wm">${esc(S.info.channel || "")}</div><div class="ph-hook">This animal has 3 hearts</div>${capSample(f.caption_style, f.caption_position)}<span class="tc">00:00:02:14</span></div>
      <div class="spec"><span><b>${esc(res)}</b></span><span>${esc(f.aspect)}</span><span>${esc(f.caption_style)}</span><span>${esc(f.language)}</span></div>
    </div>
    <section class="card"><ol class="steps">
      <li><div><b>Draft the script</b><small>The AI writes it, the Script Doctor grades and tightens it, and you can change any line before rendering.</small></div></li>
      <li><div><b>Create the video</b><small>Voice, footage, word-synced captions, sound and the render in one go, usually about a minute.</small></div></li>
      <li><div><b>Publish</b><small>To YouTube, TikTok and Instagram from the Library, or switch on publishing here.</small></div></li>
    </ol></section>`;
    return;
  }
  const multi = MULTI.has(d.style) || d.scenes.some(s => s.speaker === "B");
  const total = d.scenes.reduce((n, s) => n + words(s.narration), 0);
  const target = Math.round((f.duration || 40) * (d.style === "longform" ? 3.0 : 2.6));
  box.innerHTML = `<section class="card">
    ${sh("SC", "Script", `<span class="chip">${esc(d.style)}</span><span class="chip">${esc(d.language)}</span><span class="wc" id="wc">${total} words · ~${Math.round(total / 2.6)}s</span><button class="btn ghost sm" id="discard" type="button">${I.trash}Discard</button>`)}
    ${d.score != null ? `<div class="score"><div class="ring" data-p="${d.score}"><b>${d.score}</b></div><div class="grow"><b>Script quality score</b>${rubricHtml(d.rubric)}${d.review && d.review.length ? `<ul>${d.review.map(x => `<li>${esc(x)}</li>`).join("")}</ul>` : `<p class="hint">No issues found.</p>`}</div></div>` : ""}
    <div class="field"><label>Title</label><input type="text" data-k="title" value="${esc(d.title)}" maxlength="90"></div>
    <div class="field"><label>On-screen hook</label><input type="text" data-k="hook_text" value="${esc(d.hook_text)}" maxlength="48"></div>
    ${multi ? `<div class="grid2"><div class="field"><label>Speaker A</label><input type="text" data-cast="0" value="${esc((d.cast || [])[0] || "")}"></div>
      <div class="field"><label>Speaker B</label><input type="text" data-cast="1" value="${esc((d.cast || [])[1] || "")}"></div></div>` : ""}
    <div class="field"><label>Scenes <span class="hint">· target about ${target} words</span></label>
    <div class="scenes">${d.scenes.map((s, n) => `
      <div class="scene ${s.speaker === "B" ? "b" : "a"}${multi ? " multi" : ""}">
        <span class="num">${multi ? esc(s.speaker || "A") : String(n + 1).padStart(2, "0")}</span>
        <div class="field">
          <textarea data-i="${n}" data-s="narration" aria-label="Scene ${n + 1} narration">${esc(s.narration)}</textarea>
          <div class="row"><span class="hint">Narration</span><span class="tools"><button class="btn ghost sm" type="button" data-copy-narration="${n}" aria-label="Copy narration for scene ${n + 1}">${I.copy}Copy narration</button></span></div>
          <div class="row">
            ${multi ? `<button class="btn ghost sm" type="button" data-act="speaker" data-i="${n}" title="Switch speaker">A/B</button>` : ""}
            <input type="text" data-i="${n}" data-s="search_query" value="${esc(s.search_query)}" placeholder="footage search" aria-label="Footage search">
            <span class="tools">
              <button class="btn ghost sm" type="button" data-copy-footage="${n}" aria-label="Copy footage search for scene ${n + 1}">${I.copy}Copy footage</button>
              <button class="btn ghost sm" type="button" data-act="up" data-i="${n}" aria-label="Move up">${I.up}</button>
              <button class="btn ghost sm" type="button" data-act="down" data-i="${n}" aria-label="Move down">${I.down}</button>
              <button class="btn ghost sm" type="button" data-act="del" data-i="${n}" aria-label="Delete scene">${I.trash}</button>
            </span>
          </div>
        </div>
      </div>`).join("")}</div>
    <div class="actions"><button class="btn ghost sm" type="button" data-act="add">${I.plus}Add scene</button></div></div>
    <div class="field"><label>Description</label><textarea data-k="description">${esc(d.description)}</textarea></div>
    <div class="field"><label>Hashtags</label><input type="text" data-tags value="${esc((d.hashtags || []).join(" "))}"></div>
    <div class="go-row publish-row"><span></span><div class="publish-controls">
      <label class="switch publish-switch"><input type="checkbox" data-f="upload"${S.form.upload ? " checked" : ""}${S.info.upload ? "" : " disabled"}><span>Publish after render<small>${S.info.upload ? publishTo() : "Publishing disabled in .env"}</small></span></label>
      ${S.form.upload && S.info.upload && !S.form.offline ? `<label class="field privacy-field"><span>Visibility</span>${sel("privacy", [["private", "Private"], ["public", "Public"]], S.form.privacy || "private")}</label>` : ""}
    </div><button class="btn rec" id="render-btn" type="button"><span class="dot"></span>Render this script</button></div>
  </section>`;
  paint(box);
  box.oninput = e => {
    const el = e.target;
    if (el.dataset.k) d[el.dataset.k] = el.value;
    else if (el.dataset.s) d.scenes[+el.dataset.i][el.dataset.s] = el.value;
    else if (el.dataset.cast) { d.cast = d.cast || ["", ""]; d.cast[+el.dataset.cast] = el.value; }
    else if (el.dataset.f) {
      S.form[el.dataset.f] = el.type === "checkbox" ? el.checked : el.value;
      if (el.dataset.f === "upload") { saveForm(); drawEditor(); return; }
    }
    else if (el.hasAttribute("data-tags")) d.hashtags = el.value.split(/\s+/).filter(Boolean);
    const t = d.scenes.reduce((n, s) => n + words(s.narration), 0);
    $("#wc").textContent = `${t} words · ~${Math.round(t / 2.6)}s`;
    saveDraft();
  };
  box.onclick = async e => {
    const copyButton = e.target.closest("[data-copy-narration], [data-copy-footage]");
    if (copyButton) {
      const isNarration = copyButton.hasAttribute("data-copy-narration");
      const index = +(isNarration ? copyButton.dataset.copyNarration : copyButton.dataset.copyFootage);
      const scene = d.scenes[index];
      if (!scene) return;
      const text = isNarration ? scene.narration : scene.search_query;
      try {
        if (navigator.clipboard && navigator.clipboard.writeText) {
          await navigator.clipboard.writeText(text);
        } else {
          const temp = document.createElement("textarea");
          temp.value = text;
          temp.style.position = "fixed";
          temp.style.opacity = "0";
          document.body.appendChild(temp);
          temp.select();
          const copied = document.execCommand("copy");
          temp.remove();
          if (!copied) throw new Error("Clipboard unavailable");
        }
        toast(isNarration ? "Narration copied." : "Footage search copied.", "ok", 1800);
      } catch (_) {
        toast("Couldn't copy this text. Please select and copy it manually.", "error", 2600);
      }
      return;
    }
    const b = e.target.closest("[data-act]");
    if (!b) return;
    const n = +b.dataset.i, sc = d.scenes;
    if (b.dataset.act === "del" && sc.length > 1) sc.splice(n, 1);
    if (b.dataset.act === "up" && n > 0) [sc[n - 1], sc[n]] = [sc[n], sc[n - 1]];
    if (b.dataset.act === "down" && n < sc.length - 1) [sc[n + 1], sc[n]] = [sc[n], sc[n + 1]];
    if (b.dataset.act === "speaker") sc[n].speaker = sc[n].speaker === "B" ? "A" : "B";
    if (b.dataset.act === "add") sc.push({ narration: "", search_query: "", image_prompt: "", speaker: sc.length && sc[sc.length - 1].speaker === "A" && multi ? "B" : "A" });
    saveDraft();
    drawEditor();
  };
  $("#discard").onclick = () => { if (confirm("Discard this script?")) { S.draft = null; saveDraft(); drawEditor(); } };
  $("#render-btn").onclick = () => {
    const clean = Object.assign({}, d, { scenes: d.scenes.filter(s => s.narration.trim()) });
    if (!clean.scenes.length) return toast("The script has no narration.", "bad");
    startMake({ script: clean, topic: "", url: "", source: "" });
  };
}

// ------------------------------------------------------------------ LIBRARY
function viewLibrary() {
  $("#main").innerHTML = `
  ${head("library", "Library", "Everything you have made. Open a video to watch it, edit and re-render it, publish it or delete it.", '<button class="btn" id="open-assets" type="button">'+I.bulb+'Visual assets</button>')}
  <div class="toolbar">${seg("lib", [["", "All"], ["rendered", "Ready"], ["scheduled", "Scheduled"], ["uploaded", "Uploaded"], ["queued", "Queued"], ["failed", "Failed"]], S.lib.status)}
    <input type="search" id="lib-q" placeholder="Search titles" value="${esc(S.lib.q)}" aria-label="Search"></div>
  <div class="lib" id="lib"></div><div class="lib-pager" id="lib-pager" aria-live="polite"></div>`;
  $(".toolbar").addEventListener("click", e => {
    const b = e.target.closest("[data-seg]");
    if (!b) return;
    S.lib.status = b.dataset.v; S.lib.page = 0;
    $("[data-seg=lib]").forEach(x => x.setAttribute("aria-pressed", String(x.dataset.v === S.lib.status)));
    drawLibrary();
  });
  let t;
  $("#lib-q").oninput = e => { clearTimeout(t); t = setTimeout(() => { S.lib.q = e.target.value; S.lib.page = 0; drawLibrary(); }, 200); };
  $("#open-assets").onclick = viewAssets;
  drawLibrary();
  const deep = +(location.hash.split("/")[1] || 0);  // #library/12 opens video 12: a link to one video
  if (deep) openVideo(deep);
}

async function drawLibrary() {
  const box = $("#lib");
  if (!box) return;
  let payload, vs;
  const offset = S.lib.page * S.lib.pageSize;
  try {
    payload = await get(`/api/videos/page?status=${encodeURIComponent(S.lib.status)}&q=${encodeURIComponent(S.lib.q)}&limit=${S.lib.pageSize}&offset=${offset}`);
    vs = payload.items || [];
  } catch (e) { box.innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  if (!vs.length) {
    box.innerHTML = S.lib.status || S.lib.q ? empty("NO MATCH", "Nothing matches", "Try another filter or search.")
      : empty("EMPTY REEL", "No videos yet", `<a href="#create">Make your first Short</a> and it shows up here.`);
  } else {
    box.innerHTML = vs.map(v => `
    <button class="vcard" type="button" data-video-id="${v.id}" aria-label="Open video ${v.id}">
      <div class="thumb">${v.has_cover ? `<img src="/files/${v.id}/cover.jpg" alt="" loading="lazy">` : `<div class="ph">${v.status === "failed" ? "failed" : "no frame"}</div>`}
        <div class="tl"><span class="chip ${STATUS_CHIP[v.status] || ""}">${esc(v.status)}</span>${v.score != null ? `<span class="chip">${v.score}</span>` : ""}</div>
        ${v.duration ? `<span class="dur">${fmtSec(v.duration)}</span>` : ""}</div>
      <div class="meta"><span class="sub">#${String(v.id).padStart(3, "0")} · ${esc(v.style || "video")}${v.language ? ` · ${esc(v.language)}` : ""}</span>
        <b>${esc(shortTitle(v.title) || "(untitled)")}</b>
        <span class="sub">${ago(v.created)}${v.parent_id ? " · translation" : ""}${v.views != null ? ` · ${fmtNum(v.views)} views` : ""}</span></div>
    </button>`).join("");
  }
  // Capture taps at the library container so nested thumbnail overlays cannot swallow them.
  if (!box.dataset.videoTapBound) {
    box.dataset.videoTapBound = "1";
    box.addEventListener("click", event => {
      const card = event.target.closest("[data-video-id]");
      if (!card || !box.contains(card)) return;
      event.preventDefault();
      event.stopPropagation();
      const id = Number(card.dataset.videoId);
      if (Number.isSafeInteger(id) && id > 0) {
        openVideo(id).catch(error => toast(esc(error.message || "Could not open video."), "bad"));
      }
    }, true);
  }
  const pager = $("#lib-pager");
  if (pager) {
    const pages = Math.max(1, Math.ceil((payload.total || 0) / S.lib.pageSize));
    pager.innerHTML = `<button class="btn sm" type="button" id="lib-prev" ${S.lib.page <= 0 ? "disabled" : ""}>← Previous</button>
      <span class="hint">Page ${S.lib.page + 1} of ${pages} · ${fmtNum(payload.total || 0)} videos</span>
      <button class="btn sm" type="button" id="lib-next" ${!payload.has_more ? "disabled" : ""}>Next →</button>`;
    $("#lib-prev").onclick = () => { if (S.lib.page > 0) { S.lib.page--; drawLibrary(); } };
    $("#lib-next").onclick = () => { if (payload.has_more) { S.lib.page++; drawLibrary(); } };
  }
}

function publishTo() {
  const name = { youtube: "YouTube", tiktok: "TikTok", instagram: "Instagram", facebook: "Facebook", threads: "Threads", x: "X", linkedin: "LinkedIn", bluesky: "Bluesky", pinterest: "Pinterest" };
  const list = (S.info.publish_to || ["youtube"]).map(p => name[p] || p).join(", ");
  return `${list}${(S.info.publish_to || ["youtube"]).includes("youtube") ? ` · ${S.info.privacy}, or scheduled` : ""}`;
}
// Where a video still has to go: YouTube until it has an id, every other network until it is out.
const POSTED = new Set(["posted", "scheduled", "submitted", "draft"]);
function toPublish(v, m) {
  const done = m.published || {};
  return (S.info.publish_to || ["youtube"]).filter(p => p === "youtube" ? !v.youtube_id : !POSTED.has((done[p] || {}).status));
}

function localDateTimeValue(value) {
  if (!value) return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  return new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
}
function postsHtml(published) {
  const items = Object.entries(published || {});
  if (!items.length) return "";
  const name = { tiktok: "TikTok", instagram: "Instagram", facebook: "Facebook", threads: "Threads", x: "X", linkedin: "LinkedIn", bluesky: "Bluesky", pinterest: "Pinterest" };
  return `<div class="chips posts">${items.map(([p, r]) => {
    const tone = POSTED.has(r.status) ? "ok" : r.status === "skipped" ? "" : "bad";
    const label = `${esc(name[p] || p)} · ${esc(r.status)}`;
    const tip = r.error ? ` title="${esc(r.error)}"` : "";
    return r.url && /^https:\/\//.test(r.url) ? `<a class="chip ${tone}" href="${esc(r.url)}" target="_blank" rel="noopener"${tip}>${label} ↗</a>` : `<span class="chip ${tone}"${tip}>${label}</span>`;
  }).join("")}</div>`;
}

async function openVideo(id) {
  let v;
  try { v = await get("/api/videos/" + id); } catch (e) { return toast(esc(e.message), "bad"); }
  const m = v.metadata || {}, sc = v.script;
  const panel = $("#drawer-panel");
  const review = Array.isArray(m.review) ? m.review : [];
  const tags = Array.isArray(v.tags) ? v.tags : typeof v.tags === "string" ? v.tags.split(/[,\n]/).map(t => t.trim()).filter(Boolean) : [];
  panel.innerHTML = `
    <button class="btn ghost close" type="button" data-close aria-label="Close">${I.x}</button>
    <div class="player">${v.video ? `<video src="/files/${id}/${esc(v.video)}" controls playsinline webkit-playsinline preload="auto"${v.has_cover ? ` poster="/files/${id}/cover.jpg"` : ""}></video>`
      : v.has_cover ? `<img src="/files/${id}/cover.jpg" alt="">` : empty("NO FILE", "The video file is gone", v.youtube_id ? "It lives on YouTube now." : "")}
      <div class="actions">${v.video ? `<a class="btn sm" href="/files/${id}/${esc(v.video)}?download=1">${I.dl}MP4</a>` : ""}${v.has_srt ? `<a class="btn sm" href="/files/${id}/captions.srt?download=1">${I.dl}Captions</a>` : ""}${v.has_clip_ideas ? `<a class="btn sm" href="/files/${id}/clip_ideas.json?download=1">${I.dl}10 clip ideas</a>` : ""}</div>
    </div>
    <div>
      <p class="eyebrow"><b>#${String(id).padStart(3, "0")}</b>Video</p>
      <div class="chips"><span class="chip ${STATUS_CHIP[v.status] || ""}">${esc(v.status)}</span>${v.publish_at && !v.youtube_id ? '<span class="chip blue">Publish time saved</span>' : ""}${v.style ? `<span class="chip">${esc(v.style)}</span>` : ""}${m.edit_style ? `<span class="chip">${esc(m.edit_style)} edit</span>` : ""}${v.language ? `<span class="chip">${esc(v.language)}</span>` : ""}${v.parent_id ? `<span class="chip" data-open="${v.parent_id}">translation of #${v.parent_id}</span>` : ""}</div>
      <h2>${esc(v.title)}</h2>
      ${v.youtube_id ? `<p><a class="btn sm" href="https://youtube.com/shorts/${esc(v.youtube_id)}" target="_blank" rel="noopener">${I.yt}Open on YouTube</a>${v.publish_at ? ` <span class="muted">goes public ${esc(new Date(v.publish_at).toLocaleString())}</span>` : ""}</p>` : ""}
      ${postsHtml(m.published)}
      ${v.error ? `<div class="banner">${I.info}<p>${esc(v.error)}</p></div>` : ""}
      ${v.video && !v.youtube_id ? `<section class="card approval-card">
        <p class="eyebrow">Publishing controls</p>
        <p><span class="chip ${v.approval_status === "approved" ? "ok" : "accent"}">${esc(v.approval_status || "pending")} approval</span>
          <span class="hint">${S.info.upload ? "Publishing is enabled in settings." : "Publishing is disabled (UPLOAD=false); approving will not upload."}</span></p>
        <div class="actions">
          <button class="btn sm" type="button" id="d-approval">${v.approval_status === "approved" ? "Revoke approval" : "Approve publishing"}</button>
        </div>
        <div class="field"><label for="d-publish-at">Publish time (your device's local time, optional)</label>
          <input id="d-publish-at" type="datetime-local" value="${esc(localDateTimeValue(v.publish_at))}" min="${esc(localDateTimeValue(new Date(Date.now() + 15 * 60000).toISOString()))}">
          <p class="hint">Save a future time, then approve the video. Nothing uploads until you press Publish and publishing is enabled.</p>
        </div>
        <div class="actions">
          <button class="btn sm" type="button" id="d-save-schedule">Save schedule</button>
          <button class="btn ghost sm" type="button" id="d-clear-schedule">Clear time</button>
        </div>
      </section>` : ""}
      <div class="actions">
        ${v.video && toPublish(v, m).length && v.approval_status === "approved" && S.info.upload ? `<button class="btn primary sm" type="button" id="d-up">${I.upload}Publish${toPublish(v, m).length < (S.info.publish_to || []).length ? " the rest" : ""}</button>` : ""}
        ${sc ? `<button class="btn sm" type="button" id="d-edit">${I.pen}Edit & re-render</button>` : ""}
        <button class="btn sm danger" type="button" id="d-del">${I.trash}Delete</button>
      </div>
      ${v.video && sc && (m.visuals || []).length ? '<section class="card"><p class="eyebrow">Localization</p><p class="muted">Create a separate video in another language. Purffle translates every scene and overlay, generates new narration/dialogue, and reuses this video\'s visual sequence.</p><div class="field"><label for="d-translate-lang">Target language code</label><input id="d-translate-lang" maxlength="32" placeholder="e.g. es, hi, ja, de"></div><div class="actions"><button class="btn sm" type="button" id="d-translate">Create translated video</button></div></section>' : ""}
      ${v.score != null ? `<div class="score"><div class="ring" data-p="${v.score}"><b>${v.score}</b></div><div class="grow"><b>Script quality score</b>${rubricHtml(m.rubric)}${review.length ? `<ul>${review.map(x => `<li>${esc(x)}</li>`).join("")}</ul>` : ""}</div></div>` : ""}
      <dl class="kv">
        <dt>Length</dt><dd>${fmtSec(v.duration)}</dd>
        ${m.resolution ? `<dt>Size</dt><dd>${esc(m.resolution)}</dd>` : ""}
        <dt>Voice</dt><dd>${esc(v.voice || m.voice || "")}</dd>
        <dt>Script by</dt><dd>${esc(v.llm || "")}</dd>
        ${v.topic ? `<dt>Topic</dt><dd>${esc(v.topic)}</dd>` : ""}
        ${v.views != null ? `<dt>Views</dt><dd>${fmtNum(v.views)} · ${fmtNum(v.likes)} likes · ${fmtNum(v.comments)} comments</dd>` : ""}
        <dt>Made</dt><dd>${esc(new Date(v.created_at).toLocaleString())}</dd>
        <dt>Folder</dt><dd class="mono" title="${esc(v.folder || "")}">${esc((v.folder || "").split(/[\\/]/).slice(-2).join("/"))}</dd>
      </dl>
      ${v.description ? `<div class="desc">${esc(v.description)}</div>` : ""}
      ${tags.length ? `<div class="chips">${tags.map(t => `<span class="chip">${esc(t)}</span>`).join("")}</div>` : ""}
    </div>`;
  paint(panel);
  $("#drawer").hidden = false;
  document.body.style.overflow = "hidden";
  const up = $("#d-up");
  if (up) up.onclick = async () => { up.disabled = true; try { await post("/api/upload/" + id); toast("Upload queued — follow it in Queue.", "info"); tick(); } catch (e) { up.disabled = false; toast(esc(e.message), "bad"); } };
  const translate = $("#d-translate");
  if (translate) translate.onclick = async () => {
    const language = ($("#d-translate-lang")?.value || "").trim();
    if (!language) return toast("Enter a target language code first.", "bad");
    translate.disabled = true; translate.textContent = "Starting…";
    try {
      const result = await post("/api/videos/" + id + "/translate", { language });
      if (result.job) { S.seen.set(result.job, "queued"); tick(); toast("Translation queued. Follow its progress in Queue.", "info"); }
      else toast("Translation job started.", "info");
      translate.textContent = "Translation queued";
    } catch (e) { translate.disabled = false; translate.textContent = "Create translated video"; toast(esc(e.message), "bad"); }
  };
  const approval = $("#d-approval");
  if (approval) approval.onclick = async () => {
    approval.disabled = true;
    try {
      await post(`/api/videos/${id}/approval`, { approved: v.approval_status !== "approved" });
      toast(v.approval_status === "approved" ? "Approval revoked." : "Publishing approved.", "ok");
      await openVideo(id);
      drawLibrary();
    } catch (e) { approval.disabled = false; toast(esc(e.message), "bad"); }
  };
  const saveSchedule = async (value) => {
    try {
      const publish_at = value ? new Date(value).toISOString() : "";
      await post(`/api/videos/${id}/schedule`, { publish_at });
      toast(value ? "Publish time saved. Approve separately before publishing." : "Publish time cleared.", "ok");
      await openVideo(id);
      drawLibrary();
    } catch (e) { toast(esc(e.message), "bad"); }
  };
  const schedule = $("#d-publish-at");
  const scheduleSave = $("#d-save-schedule");
  if (scheduleSave && schedule) scheduleSave.onclick = () => {
    if (!schedule.value) return toast("Choose a future date and time, or use Clear time.", "bad");
    if (new Date(schedule.value).getTime() <= Date.now()) return toast("Choose a time at least 15 minutes in the future.", "bad");
    saveSchedule(schedule.value);
  };
  const scheduleClear = $("#d-clear-schedule");
  if (scheduleClear) scheduleClear.onclick = () => saveSchedule("");
  const ed = $("#d-edit");
  if (ed) ed.onclick = () => {
    S.draft = Object.assign({}, sc, { title: (sc.title || "").replace(/\s*#shorts$/i, "") });
    saveDraft();
    if (sc.language) S.form.language = sc.language;
    if (sc.style) S.form.style = sc.style;
    saveForm();
    closeDrawer();
    location.hash = "#create";
    if (S.view === "create") route();
  };
  $("#d-del").onclick = async () => {
    if (!confirm("Delete this video and its folder from your computer? (Nothing is removed from YouTube.)")) return;
    try { await post(`/api/videos/${id}/delete`); closeDrawer(); toast("Deleted.", "ok"); drawLibrary(); } catch (e) { toast(esc(e.message), "bad"); }
  };
}
async function openDirectorNotes(id) {
  const drawer = $("#drawer"), panel = $("#drawer-panel");
  panel.innerHTML = `<button class="btn ghost close" type="button" data-close aria-label="Close">${I.x}</button>
    <p class="eyebrow"><b>#${String(id).padStart(3, "0")}</b>Creative Director</p>
    <h2>Director notes</h2><p class="hint">The production plan that guided the visuals, camera movement and sound accents.</p>
    <pre class="director-notes">Loading notes…</pre>`;
  drawer.hidden = false;
  document.body.style.overflow = "hidden";
  try {
    const response = await fetch(`/files/${id}/director_notes.md`, { cache: "no-store" });
    if (!response.ok) throw new Error(response.status === 404 ? "Director notes are not available for this video." : "Could not load director notes.");
    const notes = await response.text();
    const pre = $(".director-notes", panel);
    if (pre) pre.textContent = notes;
  } catch (error) {
    const pre = $(".director-notes", panel);
    if (pre) pre.textContent = error.message || "Could not load director notes.";
  }
}

function closeDrawer() {
  const d = $("#drawer");
  if (d.hidden) return;
  $$("video", d).forEach(v => v.pause());
  d.hidden = true;
  document.body.style.overflow = "";
}

async function startAutoCreator() {
  if (!confirm("Let Purffle refresh performance notes, choose a fresh topic, make a video, and use the current upload setting?")) return;
  try {
    const r = await post("/api/make-next", payload());
    S.seen.set(r.job, "queued");
    S.createJob = { id: r.job, kind: "make", session: TOKEN };
    store.set("createJob", S.createJob);
    toast("Auto Creator is choosing a topic and making the next video.", "info", 4000);
    location.hash = "#create";
    tick();
  } catch (e) { toast(esc(e.message), "bad"); }
}

async function openJobHistory() {
  const drawer = $("#drawer"), panel = $("#drawer-panel");
  panel.innerHTML = `<button class="btn ghost close" type="button" data-close aria-label="Close">${I.x}</button>
    <p class="eyebrow"><b>03</b>Queue archive</p>
    <h2>Past job logs</h2>
    <p class="hint">Older runs are kept here so the main Queue stays tidy. Scroll to inspect a job and expand its log.</p>
    <div id="job-history-list" class="job-history-list">${empty("LOADING", "Loading saved runs…", "")}</div>`;
  drawer.hidden = false;
  document.body.style.overflow = "hidden";
  try {
    const jobs = await get("/api/jobs/history");
    const list = $("#job-history-list", panel);
    if (!list) return;
    list.innerHTML = jobs.length ? jobs.map(j => {
      const r = j.result || {};
      return `<details class="history-job">
        <summary><span class="status-pill ${esc(j.status)}">${esc(j.status)}</span><b>#${String(j.id).padStart(3,"0")} · ${esc(r.title || j.label || j.kind)}</b><small>${esc(j.kind)} · ${j.created ? esc(new Date(j.created*1000).toLocaleString()) : "time unavailable"}</small></summary>
        ${r.error ? `<p class="err">${esc(r.error)}</p>` : ""}
        <pre class="log history-log">${esc((j.log || []).join("\n")) || "No log was saved for this run."}</pre>
      </details>`;
    }).join("") : empty("NO HISTORY", "No saved jobs yet", "Future runs will appear here.");
  } catch (error) {
    const list = $("#job-history-list", panel);
    if (list) list.innerHTML = `<div class="empty">${esc(error.message || "Could not load job history.")}</div>`;
  }
}

// ------------------------------------------------------------------ QUEUE
const openLogs = new Set();
function viewQueue() {
  $("#main").innerHTML = `${head("queue", "Queue", "Recent jobs at a glance. Older runs and their full logs stay available when you need them.")}<div class="queue-tools"><span class="hint">Showing the latest 7 jobs</span><button class="btn ghost" type="button" data-job-history>${I.doc}See more past logs</button></div><div class="jobs" id="jobs"></div>`;
  drawJobs();
  // Fetch the current server snapshot on every Queue visit, including direct page reloads.
  tick();
}
function updateQueueLive() {
  const box = $("#jobs");
  if (!box) return;
  const cards = new Map($$("[data-job-card]", box).map(card => [Number(card.dataset.jobCard), card]));
  // Only rebuild when the queue's structure changes (new/removed jobs or a status transition).
  // Normal SSE progress/log events update existing nodes in place, preventing the log pane from flashing.
  if (cards.size !== S.jobs.length || S.jobs.some(j => {
    const card = cards.get(j.id);
    return !card || card.dataset.jobStatus !== j.status;
  })) {
    drawJobs();
    return;
  }
  for (const j of S.jobs) {
    const card = cards.get(j.id);
    const log = $(".log", card);
    if (log) {
      const nextLines = j.log || [];
      const existing = $$(".log-line", log);
      const existingLines = existing.map(line => line.textContent);
      const same = existingLines.length === nextLines.length && existingLines.every((line, index) => line === nextLines[index]);
      if (!same) {
        const wasAtBottom = log.scrollHeight - log.scrollTop - log.clientHeight < 30;
        let overlap = 0;
        for (let size = Math.min(existingLines.length, nextLines.length); size > 0; size--) {
          let matches = true;
          for (let k = 0; k < size; k++) if (existingLines[existingLines.length - size + k] !== nextLines[k]) { matches = false; break; }
          if (matches) { overlap = size; break; }
        }
        if (overlap) {
          const keep = existing.slice(existing.length - overlap);
          for (const line of existing) if (!keep.includes(line)) line.remove();
          for (const value of nextLines.slice(overlap)) { const line = document.createElement("span"); line.className = "log-line"; line.textContent = value; log.append(line); }
        } else {
          log.replaceChildren();
          for (const value of nextLines) { const line = document.createElement("span"); line.className = "log-line"; line.textContent = value; log.append(line); }
        }
        if (!nextLines.length) log.textContent = "…";
        if (wasAtBottom) log.scrollTop = log.scrollHeight;
      }
    }
    const fill = $(".pbar i", card);
    if (fill) { fill.dataset.w = j.status === "failed" ? 100 : j.pct; fill.style.width = `${fill.dataset.w}%`; }
    const stage = (STAGES.find(([key]) => key === j.stage) || [0, j.stage])[1];
    const small = $(".t small", card);
    if (small) {
      const running = j.status === "running";
      const took = j.started ? Math.round(((j.finished || Date.now() / 1000) - j.started)) : null;
      const summary = `<span class="status-pill ${esc(j.status)}">${esc(j.status)}</span>${running && stage ? ` · ${esc(stage)}` : ""}${running ? ` · ${esc(progressText(j))}` : ""}${running && j.message ? ` · ${esc(j.message)}` : ""}${took != null ? ` · ${fmtSec(took)}` : ""}`;
      if (small.innerHTML !== summary) small.innerHTML = summary;
    }
    const timeline = $(".timeline", card);
    if (timeline && j.status === "running") {
      const idx = STAGES.findIndex(([key]) => key === j.stage);
      const nextTimeline = STAGES.map(([key, label], n) => `<span class="${n < idx ? "done" : n === idx ? "now" : ""}">${label}</span>`).join("");
      if (timeline.innerHTML !== nextTimeline) timeline.innerHTML = nextTimeline;
    }
  }
}

function drawJobs() {
  const box = $("#jobs");
  if (!box) return;
  if (!S.jobs.length) { box.innerHTML = empty("STANDING BY", "Nothing running", "Jobs you start from Create, Ideas or Clip show up here."); return; }
  const scroll = {};
  $$(".log", box).forEach(l => { scroll[l.dataset.id] = l.scrollHeight - l.scrollTop - l.clientHeight < 30; });
  box.innerHTML = S.jobs.map(j => {
    const r = j.result || {};
    const running = j.status === "running";
    const open = running || openLogs.has(j.id);
    const took = j.started ? Math.round(((j.finished || Date.now() / 1000) - j.started)) : null;
    const stage = (STAGES.find(([k]) => k === j.stage) || [0, j.stage])[1];
    return `<div class="job ${j.status}" data-job-card="${j.id}" data-job-status="${j.status}">
      <div class="job-top"><span class="jid">#${String(j.id).padStart(3, "0")}</span><span class="kind">${KIND_ICON[j.kind] || I.film}</span>
        <div class="t"><b>${esc(r.title || j.label)}</b><small><span class="status-pill ${j.status}">${j.status}</span>${running && stage ? ` · ${esc(stage)}` : ""}${running ? ` · ${esc(progressText(j))}` : ""}${running && j.message ? ` · ${esc(j.message)}` : ""}${took != null ? ` · ${fmtSec(took)}` : ""}</small></div>
        <span class="acts">${j.source !== "python" && (j.status === "queued" || running) ? `<button class="btn ghost sm" type="button" data-cancel="${j.id}">Cancel</button>` : ""}
        ${j.status === "done" && r.id ? `<button class="btn sm" type="button" data-open="${r.id}">${I.play}Watch</button>` : ""}
        ${j.source !== "python" && ["failed", "cancelled"].includes(j.status) && j.kind !== "upload" ? `<button class="btn sm" type="button" data-retry="${j.id}">Recover</button>` : ""}
        ${j.status === "done" && j.kind === "draft" ? `<a class="btn sm" href="#create">${I.pen}Edit</a>` : ""}
        <button class="btn ghost sm" type="button" data-log="${j.id}">${open ? "Hide log" : "Log"}</button>
        ${j.log && j.log.length ? `<button class="btn ghost sm" type="button" data-copy-logs="${j.id}">${I.copy}Copy logs</button>` : ""}</span>
      </div>
      ${running ? (() => { const idx = STAGES.findIndex(([k]) => k === j.stage);
        return `<div class="timeline">${STAGES.map(([k, label], n) => `<span class="${n < idx ? "done" : n === idx ? "now" : ""}">${label}</span>`).join("")}</div>`; })() : ""}
      ${j.status !== "cancelled" ? `<div class="pbar"><i data-w="${j.status === "failed" ? 100 : j.pct}"></i></div>` : ""}
      ${r.error ? `<div class="err">${esc(r.error)}</div>` : ""}
      ${r.clips ? `<div class="chips">${r.clips.map(c => `<span class="chip ${c.ok ? "ok" : "bad"}"${c.id ? ` data-open="${c.id}"` : ""}${c.reason ? ` title="${esc(c.reason)}"` : ""}>${esc(shortTitle(c.title) || "clip")}${c.score != null ? ` · <b>${c.score}</b>` : ""}</span>`).join("")}</div>` : ""}
      ${open ? `${j.status === "done" && j.kind === "make" && r.id ? `<div class="log-tools"><button class="btn ghost sm" type="button" data-director-notes="${r.id}">${I.doc}Director notes</button></div>` : ""}<pre class="log" data-id="${j.id}">${(j.log || []).map(line => `<span class="log-line">${esc(line)}</span>`).join("") || "…"}</pre>` : ""}
    </div>`;
  }).join("");
  paint(box);
  $$(".log", box).forEach(l => { if (scroll[l.dataset.id] !== false) l.scrollTop = l.scrollHeight; });
  box.onclick = async e => {
    const director = e.target.closest("[data-director-notes]");
    if (director) { await openDirectorNotes(+director.dataset.directorNotes); return; }
    const copyLogs = e.target.closest("[data-copy-logs]");
    if (copyLogs) {
      const job = S.jobs.find(item => item.id === +copyLogs.dataset.copyLogs);
      const text = job ? [
        `Job #${String(job.id).padStart(3, "0")} — ${job.result?.title || job.label || job.kind}`,
        `Status: ${job.status}`,
        `Stage: ${job.stage || "unknown"}`,
        `Started: ${job.started ? new Date(job.started * 1000).toISOString() : "unknown"}`,
        `Finished: ${job.finished ? new Date(job.finished * 1000).toISOString() : "not finished"}`,
        "",
        ...(job.log || []),
      ].join("\\n") : "";
      if (!text) { toast("No logs available for this job.", "info"); return; }
      try {
        if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(text);
        else {
          const area = document.createElement("textarea");
          area.value = text; area.setAttribute("readonly", ""); area.style.position = "fixed"; area.style.opacity = "0";
          document.body.append(area); area.select();
          const ok = document.execCommand("copy"); area.remove();
          if (!ok) throw new Error("Clipboard unavailable");
        }
        toast("All logs for this job copied.", "ok", 2200);
      } catch {
        toast("Couldn't access clipboard. Open the log and copy it manually.", "bad", 3200);
      }
      return;
    }
    const lg = e.target.closest("[data-log]");
    if (lg) { const id = +lg.dataset.log; openLogs.has(id) ? openLogs.delete(id) : openLogs.add(id); drawJobs(); }
    const retry = e.target.closest("[data-retry]");
    if (retry) {
      retry.disabled = true;
      try {
        const result = await post(`/api/jobs/${retry.dataset.retry}/retry`);
        toast(`Recovery job #${result.job} queued. Generation restarts from the beginning; publishing is disabled for safety.`, "info", 6500);
        tick();
      } catch (error) { toast(esc(error.message), "bad"); retry.disabled = false; }
      return;
    }
    const c = e.target.closest("[data-cancel]");
    if (c) {
      c.disabled = true;
      c.textContent = "Cancelling…";
      try {
        await post("/api/jobs/" + c.dataset.cancel + "/cancel");
        toast("Cancellation requested — active work is being stopped.", "info", 3500);
      } catch (error) {
        c.disabled = false;
        c.textContent = "Cancel";
        toast(esc(error.message), "bad");
      }
      tick();
    }
  };
}

// ------------------------------------------------------------------ IDEAS
async function viewIdeas() {
  const main = $("#main");
  if (!main.innerHTML.trim()) main.innerHTML = head("ideas", "Ideas", "") + empty("LOADING", "Reading the idea queue…", "");
  let data;
  try { data = await get("/api/ideas"); } catch (e) { main.innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  if (S.view !== "ideas") return;
  const styles = FORMATS.map(([k, n]) => [k, n]);
  main.innerHTML = `
  ${head("ideas", "Ideas", "Plan a week of videos in one go. The autopilot and Create's idea queue always use these first, oldest first.")}
  <div class="grid2">
    <section class="card">${sh("01", "Plan with AI", "uses real YouTube searches")}
      <div class="field"><label>Niche (optional)</label><input type="text" id="plan-niche" placeholder="e.g. space and the universe — blank uses your NICHES"></div>
      <div class="field"><label>How many</label><div class="range-row"><input type="range" id="plan-n" min="3" max="30" value="10"><output id="plan-out">10</output></div></div>
      <div class="actions end"><button class="btn primary" id="plan-go" type="button">${I.spark}Plan ideas</button></div>
    </section>
    <section class="card">${sh("02", "Add your own")}
      <div class="field"><label>Idea</label><input type="text" id="idea-s" placeholder="e.g. The man who survived two atomic bombs"></div>
      <div class="field"><label>Format</label><select id="idea-f">${styles.map(([k, n]) => `<option value="${k}">${n}</option>`).join("")}</select></div>
      <div class="actions end"><button class="btn" id="idea-add" type="button">${I.plus}Add to queue</button></div>
    </section>
  </div>
  <section class="card">${sh("03", "In the queue", `${data.pending.length} waiting`)}
    ${data.pending.length ? `<div class="list">${data.pending.map(i => `
      <div class="item"><span class="ix">#${String(i.id).padStart(3, "0")}</span>
        <div class="grow"><b>${esc(i.subject)}</b>${i.notes ? `<small>${esc(i.notes)}</small>` : ""}</div><span class="chip ${i.style ? "accent" : ""}">${esc(i.style || "auto")}</span>
        <button class="btn sm" type="button" data-make="${i.id}">${I.play}Make now</button>
        <button class="btn ghost sm" type="button" data-del="${i.id}" aria-label="Remove">${I.trash}</button></div>`).join("")}</div>`
      : empty("NOTHING PLANNED", "The queue is empty", "Plan some ideas with AI, or add your own.")}
  </section>
  ${data.used.length ? `<section class="card">${sh("04", "Recently made")}<div class="list">${data.used.map(i => `
      <div class="item"><span class="chip">${esc(i.style || "auto")}</span><div class="grow"><b>${esc(i.subject)}</b><small>${ago(i.used_at)}</small></div>
      ${i.video_id ? `<button class="btn ghost sm" type="button" data-open="${i.video_id}">${I.play}Watch</button>` : ""}</div>`).join("")}</div></section>` : ""}`;
  $("#plan-n").oninput = e => { $("#plan-out").textContent = e.target.value; };
  $("#plan-go").onclick = async () => {
    try { await post("/api/plan", { count: +$("#plan-n").value, niche: $("#plan-niche").value }); toast("Planning ideas… (see Queue)", "info"); tick(); }
    catch (e) { toast(esc(e.message), "bad"); }
  };
  $("#idea-add").onclick = async () => {
    const s = $("#idea-s").value.trim();
    if (!s) return;
    try { await post("/api/ideas", { subject: s, style: $("#idea-f").value }); viewIdeas(); refreshInfo(); } catch (e) { toast(esc(e.message), "bad"); }
  };
  main.onclick = async e => {
    const d = e.target.closest("[data-del]"), m = e.target.closest("[data-make]");
    if (d) { await post(`/api/ideas/${d.dataset.del}/delete`).catch(() => {}); viewIdeas(); refreshInfo(); }
    if (m) {
      const idea = data.pending.find(i => i.id === +m.dataset.make);
      await post(`/api/ideas/${idea.id}/delete`).catch(() => {});
      const topic = idea.notes ? `${idea.subject} (angle: ${idea.notes})` : idea.subject;
      try { await post("/api/make", payload({ topic, url: "", source: "", style: idea.style || "" })); toast("Making it now — see Queue.", "info"); tick(); viewIdeas(); refreshInfo(); }
      catch (err) { toast(esc(err.message), "bad"); }
    }
  };
}
async function refreshInfo() { try { S.info = await get("/api/info"); status(); } catch { /* ignore */ } }

// ------------------------------------------------------------------ CLIP
function viewClip() {
  const c = Object.assign({ source: "", count: 3, crop: "center", edit_style: "auto", upload: false, brief: "", jump_cuts: true, zoom: true },
    store.get("clip", {}));
  $("#main").innerHTML = `
  ${head("clip", "Clip a long video", "Create edited excerpts from a local video or supported public URL. The clipper samples visual frames, uses transcript and vision-capable model ranking when available, and falls back to native visual-activity ranking or scene-assisted sampling.")}
  <div class="create">
    <section class="card">${sh("01", "Source and edit")}
      <div class="field"><label>Video file or URL</label><input type="text" id="c-src" value="${esc(c.source)}" placeholder="/Users/me/Videos/podcast.mp4  or  https://…"><p class="hint">Use a local video path or a supported public video URL (yt-dlp). Private, DRM-protected or restricted streams may not work. Only clip videos you own or may reuse.</p></div>
      <div class="grid2">
        <div class="field"><label>Clips</label><div class="range-row"><input type="range" id="c-n" min="1" max="10" value="${c.count}"><output id="c-out">${c.count}</output></div></div>
        <div class="field"><label>Framing</label>${seg("crop", [["center", "Fill (crop)"], ["face", "Face crop (center fallback)"], ["blur", "Fit + blur"]], c.crop)}</div>
      </div>
      <div class="field"><label>Output look</label>${seg("edit_style", [["auto", "Auto mix"], ["cinematic", "Cinematic"], ["hype", "Hype edit"], ["manga", "Manga ink"]], c.edit_style)}<p class="hint">Auto mix rotates looks across the rendered clips.</p></div>
      <div class="field"><label>What to look for <span class="muted">(optional)</span></label><input type="text" id="c-brief" value="${esc(c.brief)}" placeholder="e.g. the funniest moments, or every tip about sleep"><p class="hint">Ranks moments for hook, context and payoff when a compatible model and transcript or sampled frames are available.</p></div>
      <div class="grid2">
        <label class="switch"><input type="checkbox" id="c-cuts"${c.jump_cuts ? " checked" : ""}><span>Cut pauses and ums<small>Tighter pacing; audio and video stay synchronized</small></span></label>
        <label class="switch"><input type="checkbox" id="c-zoom"${c.zoom ? " checked" : ""}><span>Punch-in zoom<small>Applies a subtle punch-in crop to the excerpt</small></span></label>
      </div>
      <div class="field"><label class="switch"><input type="checkbox" id="c-up"${c.upload ? " checked" : ""}${S.info.upload ? "" : " disabled"}><span>Upload the clips when done<small>Publishes clips to your configured destinations</small></span></label></div>
      <div class="go-row"><span></span><button class="btn rec" id="c-go" type="button"><span class="dot"></span>Find the best moments</button></div>
    </section>
    <section class="card">${sh("02", "How it works")}<ol class="steps">
      <li><div><b>Read the video</b><small>Samples visual frames and uses word-level transcription when available.</small></div></li>
      <li><div><b>Analyze and rank the best moments</b><small>A vision-capable model can rank sampled frames alongside the transcript for hook, action and payoff. Text-only models can rank transcript moments. If analysis is unavailable, native visual ranking and scene-assisted sampling provide a fallback.</small></div></li>
      <li><div><b>Edited in different looks</b><small>Auto mix rotates cinematic, punchy and high-contrast manga-ink treatments. Choose one look or keep the mix.</small></div></li>
    </ol></section>
  </div>`;
  const save = () => store.set("clip", c);
  $("#c-n").oninput = e => { c.count = +e.target.value; $("#c-out").textContent = c.count; save(); };
  $("#c-src").oninput = e => { c.source = e.target.value; save(); };
  $("#c-up").onchange = e => { c.upload = e.target.checked; save(); };
  $("#c-brief").oninput = e => { c.brief = e.target.value; save(); };
  $("#c-cuts").onchange = e => { c.jump_cuts = e.target.checked; save(); };
  $("#c-zoom").onchange = e => { c.zoom = e.target.checked; save(); };
  $$(`[data-seg="crop"], [data-seg="edit_style"]`, $("#main")).forEach(button => {
    button.addEventListener("click", () => {
      const key = button.dataset.seg;
      c[key] = button.dataset.v;
      $$(`[data-seg="${key}"]`, $("#main")).forEach(x =>
        x.setAttribute("aria-pressed", String(x.dataset.v === c[key])));
      save();
    });
  });
  $("#c-go").onclick = async () => {
    if (!c.source.trim()) return toast("Give a video file path or URL.", "bad");
    try { await post("/api/clip", { source: c.source.trim(), count: c.count, crop: c.crop, edit_style: c.edit_style, upload: c.upload, brief: c.brief.trim(), jump_cuts: c.jump_cuts, zoom: c.zoom }); toast("Clipping… follow it in Queue.", "info"); tick(); }
    catch (e) { toast(esc(e.message), "bad"); }
  };
}


async function viewAssets() {
  const main = $("#main");
  main.innerHTML = `
    ${head("library", "Visual assets", "Reusable illustrations, diagrams and character artwork saved across your videos.",
      '<button class="btn" id="back-videos" type="button">'+I.arrow+'Back to videos</button>')}
    <div class="toolbar">
      <input type="search" id="asset-q" placeholder="Search topics, characters or styles" aria-label="Search visual assets">
      <select id="asset-kind" aria-label="Filter visual assets">
        <option value="">All asset types</option><option value="illustration">Illustrations</option>
        <option value="diagram">Diagrams</option><option value="character">Characters</option>
      </select>
    </div>
    <div class="asset-grid" id="asset-grid">${empty("ASSETS", "Loading visual assets…", "")}</div>`;
  $("#back-videos").onclick = viewLibrary;
  let timer;
  $("#asset-q").oninput = () => { clearTimeout(timer); timer = setTimeout(drawAssets, 180); };
  $("#asset-kind").onchange = drawAssets;
  await drawAssets();
}

async function drawAssets() {
  const box = $("#asset-grid");
  if (!box) return;
  try {
    const q = $("#asset-q")?.value || "";
    const kind = $("#asset-kind")?.value || "";
    const assets = await get(`/api/assets?q=${encodeURIComponent(q)}&kind=${encodeURIComponent(kind)}`);
    if (!box.isConnected) return;
    if (!assets.length) {
      box.innerHTML = empty("NO ASSETS YET", "Your visual library is empty", "Generate a video with built-in illustrations or diagrams. Purffle will save reusable artwork here automatically.");
      return;
    }
    box.innerHTML = assets.map(a => `
      <article class="asset-card">
        <img src="${esc(a.url || ("/assets/" + encodeURIComponent(a.id)))}" alt="${esc(a.visual_type || "Visual asset")}" loading="lazy">
        <div class="asset-meta">
          <span class="chip">${esc(a.visual_type || "artwork")}</span>
          ${a.character && a.character !== "symbolic_mascot" ? `<span class="chip">${esc(a.character.replaceAll("_", " "))}</span>` : ""}
          <b>${esc(a.query || a.prompt || "Untitled visual")}</b>
          <small>${fmtNum(a.uses || 0)} uses · ${esc(a.width)}×${esc(a.height)}</small>
          <button class="btn sm" type="button" data-asset-preview="${esc(a.id)}">View details</button>
        </div>
      </article>`).join("");
    box.querySelectorAll("[data-asset-preview]").forEach(button => {
      button.onclick = () => {
        const asset = assets.find(a => a.id === button.dataset.assetPreview);
        if (!asset) return;
        const drawer = $("#drawer"), panel = $("#drawer-panel");
        panel.innerHTML = `<button class="btn ghost close" type="button" data-close aria-label="Close">${I.x}</button>
          <p class="eyebrow">Reusable visual asset</p><h2>${esc(asset.query || "Untitled visual")}</h2>
          <img class="asset-preview" src="/assets/${encodeURIComponent(asset.id)}" alt="${esc(asset.visual_type || "Visual asset")}">
          <p><b>Type:</b> ${esc(asset.visual_type || "artwork")}</p>
          <p><b>Character archetype:</b> ${esc((asset.character || "none").replaceAll("_", " "))}</p>
          <p><b>Style:</b> ${esc(asset.style_key || "default")}</p>
          <p><b>Reuse count:</b> ${fmtNum(asset.uses || 0)}</p>
          <p class="hint">${esc(asset.prompt || "")}</p>`;
        drawer.hidden = false; document.body.style.overflow = "hidden";
      };
    });
  } catch (error) {
    if (box.isConnected) box.innerHTML = empty("LIBRARY ERROR", "Could not load visual assets", esc(error.message));
  }
}

// ------------------------------------------------------------------ CHANNEL
function calibrationCard(c) {
  const rho = c.score_vs_views;
  const tone = rho == null ? "" : rho >= 0.5 ? "ok" : rho >= 0.25 ? "accent" : "bad";
  const retentionRho = c.score_vs_retention;
  const retentionTone = retentionRho == null ? "" : retentionRho >= 0.5 ? "ok" : retentionRho >= 0.25 ? "accent" : "bad";
  return `<section class="card">${sh("02", "Do the predictions hold up?")}
    <p>${rho != null ? `<span class="chip ${tone}">ρ = ${rho.toFixed(2)}</span> ` : ""}Script Doctor score vs real views: ${esc(c.verdict)}.
      <span class="muted">Spearman rank correlation over ${c.scored} scored videos public for 2+ days. This measures script-quality calibration, not a per-second audience-retention curve.</span></p>
    ${retentionRho != null ? `<p><span class="chip ${retentionTone}">ρ = ${retentionRho.toFixed(2)}</span> Script Doctor score vs YouTube average-view percentage, across ${c.retention_scored} scored videos.</p>` :
      `<p class="hint">YouTube average-view metrics are available for ${c.retention_scored || 0} videos. To enable them, turn on YouTube Analytics API in Google Cloud and run <span class="mono">purffle-shorts auth</span> again to grant Analytics read access.</p>`}
    <p class="hint">Format selection starts adapting after at least 8 mature videos have stats. Views and engagement are proxies; average-view percentage is used when available, but it is not the full second-by-second retention curve.</p>
    ${c.hours.length ? `<p class="muted">Best publish hours (${esc(c.timezone || "server local time")}): ${c.hours.map(h => `<b>${String(h.hour).padStart(2, "0")}:00</b> ${fmtNum(h.median_views)}`).join(" · ")}</p>` : ""}
  </section>`;
}

async function viewChannel() {
  const main = $("#main");
  if (!main.innerHTML.trim()) main.innerHTML = head("channel", "Channel", "") + empty("LOADING", "Reading your channel…", "");
  let ch, yt;
  try { [ch, S.info, yt] = await Promise.all([get("/api/channel"), get("/api/info"), get("/api/youtube/auth")]); } catch (e) { main.innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  if (S.view !== "channel") return;
  const i = S.info, cnt = i.counts || {};
  const live = (cnt.uploaded || 0) + (cnt.scheduled || 0);
  const top = Math.max(1, ...ch.by_style.map(s => s.avg_views));
  main.innerHTML = `
  ${head("channel", "Channel", `How your uploads are doing${ch.synced ? `, with stats from ${ago(ch.synced)}` : ""}.`, `${yt.connected ? `<span class="chip ok">YouTube connected</span>` : `<button class="btn" id="youtube-connect" type="button">Connect YouTube</button>`} <button class="btn" id="sync" type="button">${I.refresh}Refresh stats</button>`)}
  ${i.learn_from_stats ? "" : `<div class="banner">${I.spark}<p>Set <span class="mono">LEARN_FROM_STATS=true</span> in .env and new scripts will learn from what performs best here. Add <span class="mono">YOUTUBE_API_KEY</span> (or run <span class="mono">purffle-shorts auth</span> again) so stats can be read.</p></div>`}
  <div class="kpis">
    <div class="kpi"><small>Videos made</small><b>${fmtNum(i.total)}</b></div>
    <div class="kpi"><small>On YouTube</small><b>${fmtNum(live)}</b></div>
    <div class="kpi"><small>Total views</small><b>${fmtNum(i.views)}</b></div>
    <div class="kpi"><small>Ideas queued</small><b>${fmtNum(i.ideas)}</b></div>
  </div>
  ${ch.calibration && ch.calibration.videos ? calibrationCard(ch.calibration) : ""}
  ${ch.videos.length ? `<div class="grid2">
    <section class="card">${sh("03", "Average views by format")}${ch.by_style.map(s => { const metric = (ch.calibration?.styles || []).find(x => x.style === s.style); return `<div class="hbar"><span>${esc(s.style)}</span><span class="track"><i data-w="${100 * s.avg_views / top}"></i></span><span class="num">${fmtNum(s.avg_views)}</span></div>${metric?.median_engagement_percent != null ? `<p class="hint">${esc(s.style)} · median likes + comments per view: ${metric.median_engagement_percent.toFixed(2)}% (${metric.videos} mature videos)</p>` : ""}`; }).join("")}</section>
    <section class="card">${sh("04", "Best performer")}${(() => { const v = ch.videos[0]; return `<h3>${esc(v.title)}</h3><p class="muted">${fmtNum(v.views)} views · ${fmtNum(v.likes)} likes · ${esc(v.style || "")}</p><button class="btn sm" type="button" data-open="${v.id}">${I.play}Open</button>`; })()}</section>
  </div>
  ${(ch.calibration?.topics || []).length ? `<section class="card">${sh("05", "Topics with repeat evidence")}<p class="hint">Only topics with at least two mature videos are shown. This is a signal, not proof a topic caused the views.</p><div class="grid2">${ch.calibration.topics.map(t => `<div class="metric-row"><b>${esc(t.topic)}</b><span>${fmtNum(t.median_views)} median views</span><small>${t.videos} videos${t.median_engagement_percent == null ? "" : ` · ${t.median_engagement_percent.toFixed(2)}% likes + comments per view`}</small></div>`).join("")}</div></section>` : ""}
  <section class="card">${sh("06", "Videos")}<div class="table-scroll"><table><thead><tr><th>Title</th><th>Format</th><th class="num">Score</th><th class="num">Views</th><th class="num">Likes</th></tr></thead>
    <tbody>${ch.videos.map(v => `<tr><td><a href="#library" data-open="${v.id}">${esc(v.title)}</a></td><td>${esc(v.style || "")}</td><td class="num">${v.score ?? "–"}</td><td class="num">${fmtNum(v.views)}</td><td class="num">${fmtNum(v.likes)}</td></tr>`).join("")}</tbody></table></div></section>`
    : empty("NO DATA YET", "No stats yet", "Publish some videos, then refresh. View counts need a day or two to mean something.")}`;
  paint(main);
  $("#sync").onclick = async () => { try { const r = await post("/api/refresh"); toast("Refreshing all channel analytics…", "info"); trackLearningJob(r.job); } catch (e) { toast(esc(e.message), "bad"); } };
  const connect = $("#youtube-connect");
  if (connect) connect.onclick = async () => { connect.disabled = true; const popup = window.open("about:blank", "_blank"); try { const auth = await post("/api/youtube/auth"); if (popup) popup.location.href = auth.url; else window.location.href = auth.url; toast("Finish Google sign-in, then return to Studio and refresh.", "info", 6000); } catch (e) { if (popup) popup.close(); toast(esc(e.message), "bad"); connect.disabled = false; } };
}

// ------------------------------------------------------------------ GROWTH
function growthProgress(label, value, target, detail, unavailable = false) {
  const pct = unavailable || value == null ? 0 : Math.max(0, Math.min(100, value / target * 100));
  return `<div class="growth-goal">
    <div class="metric-row"><b>${esc(label)}</b><strong>${unavailable || value == null ? "Unavailable" : fmtNum(value)}</strong></div>
    <div class="track growth-track"><i data-w="${pct}"></i></div>
    <small>${esc(detail)} · ${unavailable || value == null ? "Connect YouTube Analytics" : pct.toFixed(2) + "% of target"}</small>
  </div>`;
}
async function viewGrowth() {
  const main = $("#main");
  main.innerHTML = head("growth", "Growth Manager", "Track monetization progress and decide what Purffle should make next.") + empty("LOADING", "Reading growth metrics…", "");
  let data;
  try { data = await get("/api/growth"); }
  catch (e) { main.innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  if (S.view !== "growth") return;
  drawGrowth(data);
}
function drawGrowth(data) {
  const main = $("#main");
  if (!main) return;
  const m = data.metrics || {};
  const analyticsErrors = (data.errors && data.errors.length) ? data.errors : (m.errors || []);
  const subs = m.subscribers;
  const hours = m.longform_watch_hours_365d;
  const shorts = m.shorts_views_90d;
  const unavailable = subs == null || (hours == null && shorts == null);
  main.innerHTML = `
    ${head("growth", "Growth Manager", "A realistic path to monetization: discovery through Shorts, watch time through long-form.", `<button class="btn" id="growth-refresh" type="button">${I.refresh} Refresh progress</button>`)}
    <div class="banner">${I.info}<p><b>YouTube Studio → Earn is the final authority.</b> These API figures are planning estimates; Shorts views here may not exactly match eligible public Shorts views, and not all watch time qualifies.</p></div>
    ${analyticsErrors.length ? `<section class="card"><b>Some analytics could not be refreshed</b><ul class="steps">${analyticsErrors.map(error => `<li><div><small>${esc(error)}</small></div></li>`).join("")}</ul></section>` : ""}
    <section class="card">
      ${sh("01", "Full ad-revenue eligibility")}
      ${growthProgress("Subscribers", subs, 1000, "1,000 required", subs == null)}
      ${growthProgress("Public long-form watch hours · last 365 days", hours, 4000, "4,000 valid public hours required", hours == null)}
      <div class="divider"></div>
      ${growthProgress("Shorts views · last 90 days", shorts, 10000000, "Alternative route: 10 million valid public Shorts views", shorts == null)}
      <p class="hint">Shorts-feed watch time does not count toward the 4,000-hour route. The Shorts route is a separate alternative, not an extra requirement.</p>
    </section>
    <section class="card">
      ${sh("02", "Earlier YPP access")}
      <p class="muted">In eligible countries, the expanded YPP tier generally requires 500 subscribers, 3 public uploads in 90 days, and either 3,000 valid public watch hours in 12 months or 3 million valid public Shorts views in 90 days. This is not full ad-revenue sharing.</p>
      ${growthProgress("Subscribers", subs, 500, "500 required for earlier access", subs == null)}
      ${growthProgress("Long-form watch hours · last 365 days", hours, 3000, "Alternative: 3,000 valid hours", hours == null)}
      ${growthProgress("Shorts views · last 90 days", shorts, 3000000, "Alternative: 3 million valid views", shorts == null)}
    </section>
    <section class="card">
      ${sh("03", "Purffle's publishing strategy")}
      <div class="grid2">
        <div class="metric-row"><b>Shorts</b><span>1–2 strong uploads/day</span><small>Discovery, testing hooks and finding topics that earn subscribers.</small></div>
        <div class="metric-row"><b>Long-form</b><span>1 original video/week</span><small>Start with 6–10 minutes; expand proven ideas into complete stories, not stretched Shorts.</small></div>
      </div>
      <p class="hint">Do not scale upload volume just to hit a number. Review retention, returning viewers, subscribers gained and watch time weekly.</p>
    </section>
    <section class="card">
      ${sh("04", "Next steps")}
      <ol class="steps">
        <li><div><b>Keep testing Shorts</b><small>Compare gaming, stories, comedy, mysteries and other formats using real channel results.</small></div></li>
        <li><div><b>Turn proven topics into long-form</b><small>Build a fresh 6–10 minute narrative with new context, scenes and payoff—not a stitched compilation.</small></div></li>
        <li><div><b>Build repeat viewers</b><small>Use recurring series, consistent quality and clear reasons to come back.</small></div></li>
        <li><div><b>Check the Earn tab</b><small>Verify eligible public watch hours, valid Shorts views, subscriber count and policy status in YouTube Studio.</small></div></li>
      </ol>
    </section>
    <p class="hint">Last refreshed: ${m.updated_at ? esc(ago(m.updated_at)) : "never"}${m.errors?.length ? " · Some metrics could not be read; reauthorize YouTube read access if needed." : ""}</p>`;
  paint(main);
  $("#growth-refresh").onclick = async () => {
    try { const r = await post("/api/refresh"); toast("Refreshing all channel analytics…", "info"); trackLearningJob(r.job); }
    catch (e) { toast(esc(e.message), "bad"); }
  };
}

// ------------------------------------------------------------------ LEARNING
async function viewLearning() {
  const main = $("#main");
  main.innerHTML = `${head("learning", "Creator learning", "Performance evidence, persistent notes, and the next video chosen by Purffle.")}<div id="learning-body">${empty("LOADING", "Reading creator notes…", "")}</div>`;
  let data;
  try { data = await get("/api/learning"); } catch (e) { $("#learning-body").innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  if (S.view !== "learning") return;
  drawLearning(data);
}
function drawLearning(data) {
  const root = $("#learning-body");
  if (!root) return;
  const c = data.calibration || {};
  root.innerHTML = `
    <section class="card">
      ${sh("01", "Learn from YouTube", `<span class="chip">${fmtNum(data.tracked_videos || 0)} tracked</span>`)}
      <p class="muted">Refresh stats here first. Purffle builds and saves its creator report in the background; new videos then reuse that snapshot without fetching analytics or re-analysing old videos during generation. YouTube average-view metrics can lag and are never guessed.</p>
      <div class="go-row learning-actions"><button class="btn" id="learning-refresh" type="button">${I.refresh} Refresh stats + build creator report</button></div>
      <p class="hint" id="learning-status">${data.updated_at ? `Last refreshed ${esc(ago(data.updated_at))}. Updated ${fmtNum(data.stats_updated || 0)} video records.` : "No saved creator report yet. Refresh stats here before your next video; generation will use the saved report without waiting for analytics."}</p>
      <div class="kpis">
        <div class="kpi"><small>With view counts</small><b>${fmtNum(data.videos_with_stats || 0)}</b></div>
        <div class="kpi"><small>With average-view %</small><b>${fmtNum(data.videos_with_retention || 0)}</b></div>
        <div class="kpi"><small>Mature 48h+ videos</small><b>${fmtNum(data.mature_videos || 0)}</b></div>
      </div>
    </section>
    ${Object.keys(data.stage_timings?.stages || {}).length ? `<section class="card">${sh("02", "Learned production timings")}<p class="hint">Measured from completed stage transitions and saved locally. Averages improve as more jobs finish.</p><div class="metric-list">${Object.entries(data.stage_timings.stages).sort((a,b) => (b[1].samples || 0) - (a[1].samples || 0)).map(([name,row]) => `<div class="metric-row"><b>${esc(name.replaceAll("_"," "))}</b><span>${Number(row.average_seconds || 0).toFixed(1)} s average</span><small>${fmtNum(row.samples || 0)} measured runs · latest ${Number(row.last_seconds || 0).toFixed(1)} s</small></div>`).join("")}</div></section>` : ""}
    <section class="card">
      ${sh("03", "Purffle's performance notes")}
      <p class="hint">Generated from recorded channel data. The notes are saved locally in Purffle's history database and included in Auto Creator's next-video brief.</p>
      <pre class="learning-notes">${esc(data.notes || "No performance notes saved yet. Refresh performance to create the first report.")}</pre>
    </section>
    <section class="card">
      ${sh("04", "Your instructions for future videos")}
      <p class="muted">Optional persistent guidance. Purffle combines this with performance notes; it does not override factual accuracy or make weak sample sizes look conclusive.</p>
      <textarea id="learning-manual" rows="5" maxlength="5000" placeholder="e.g. Keep the opening hook immediate, avoid repeating the same topic, make story scenes connect clearly…">${esc(data.manual_notes || "")}</textarea>
      <div class="go-row"><button class="btn" id="learning-save" type="button">${I.check} Save my notes</button></div>
    </section>
    ${(c.styles || []).length ? `<section class="card">${sh("05", "Format evidence")}<div class="metric-list">${c.styles.map(r => `<div class="metric-row"><b>${esc(r.style)}</b><span>${fmtNum(r.median_views)} median views</span><small>${r.videos} tracked videos${r.median_average_view_percentage == null ? "" : ` · ${r.median_average_view_percentage.toFixed(1)}% median average-view percentage`}</small></div>`).join("")}</div></section>` : ""}
  `;
  $("#learning-refresh").onclick = async () => {
    try { const r = await post("/api/refresh"); toast("Refreshing all channel analytics…", "info"); trackLearningJob(r.job); }
    catch (e) { toast(esc(e.message), "bad"); }
  };
  $("#learning-save").onclick = async () => {
    try {
      const r = await post("/api/learning/notes", {notes: $("#learning-manual").value});
      toast("Your creator notes are saved.", "ok");
      drawLearning(r.learning);
    } catch (e) { toast(esc(e.message), "bad"); }
  };
}
function trackLearningJob(id) {
  S.seen.set(id, "queued");
  tick();
  const poll = async () => {
    try {
      const jobs = await get("/api/jobs/" + id);
      if (jobs.status === "done") {
        toast("Channel analytics, subscriber totals and creator report refreshed.", "ok");
        if (["channel", "growth", "learning"].includes(S.view)) VIEWS[S.view]();
        return;
      }
      if (jobs.status === "failed" || jobs.status === "cancelled") {
        toast(esc(jobs.message || jobs.result?.error || "Learning refresh failed."), "bad");
        if (S.view === "learning") viewLearning();
        return;
      }
    } catch { /* a temporary server restart is handled by the next normal refresh */ }
    setTimeout(poll, 1500);
  };
  setTimeout(poll, 1200);
}

// ------------------------------------------------------------------ SYSTEM
async function viewSystem() {
  const main = $("#main");
  main.innerHTML = `${head("system", "System", "Setup checks, settings and ways to drive PurffleShorts from other tools.")}<div id="sys">${empty("RUNNING CHECKS", "Checking your setup…", "")}</div>`;
  let checks;
  try { checks = await get("/api/doctor"); } catch (e) { $("#sys").innerHTML = `<div class="empty">${esc(e.message)}</div>`; return; }
  if (S.view !== "system") return;
  const bad = checks.filter(c => c.ok === false).length;
  const mcp = JSON.stringify({ mcpServers: { "purffle-shorts": { command: "purffle-shorts", args: ["mcp"], env: { PURFFLE_HOME: "/path/to/your/purffle/folder" } } } }, null, 2);
  $("#sys").innerHTML = `
  <section class="card">${sh("01", "Setup", bad ? `<span class="chip bad">${bad} to fix</span>` : `<span class="chip ok">all good</span>`)}
    <div class="checks">${checks.map(c => `<div class="check"><span class="m ${c.ok === true ? "ok" : c.ok === false ? "bad" : "info"}">${c.ok === true ? "✓" : c.ok === false ? "✕" : "·"}</span><span>${esc(c.label)}</span><span>${esc(c.detail)}</span></div>`).join("")}</div>
    <p class="hint">Settings live in <span class="mono">.env</span> next to where you started the Studio. Restart it after editing.</p></section>
  <div class="grid2">
    <section class="card">${sh("02", "Use it from Claude and other AI apps")}
      <p class="muted">Add this to Claude Desktop, Claude Code, Cursor or any MCP client, then ask: “make a 30-second Short about why cats purr”.</p>
      <pre class="code" id="mcp">${esc(mcp)}</pre><div class="actions end"><button class="btn sm" id="copy" type="button">${I.copy}Copy</button></div></section>
    <section class="card">${sh("03", "Command line")}<pre class="code">purffle-shorts run                 # autopilot
purffle-shorts make --style chat   # one video
purffle-shorts make --url https://…
purffle-shorts clip talk.mp4 --count 3
purffle-shorts plan --count 14
purffle-shorts stats
purffle-shorts doctor</pre></section>
  </div>
  <p class="hint">PurffleShorts ${esc(S.info.version)} · <a href="https://github.com/Chamanrajragu/purffle-shorts" target="_blank" rel="noopener">GitHub</a></p>`;
  $("#copy").onclick = async () => { try { await navigator.clipboard.writeText(mcp); toast("Copied.", "ok", 2000); } catch { toast("Select the text and copy it.", "info"); } };
}

boot();
