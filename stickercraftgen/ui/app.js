const state = {
  weapons: [],
  skins: [],
  activeWeaponId: 7,
  activeSkin: null,
  floatVal: 0.01,
  seed: 420,
  mode: "SHOWCASE",
  profiles: {},
  customPrompts: {},
  slots: [],
  selectedSlot: 0,
  viewMode: "3d",
  yaw: 0.0,
  pitch: 0.0,
  zoom: 1.0,
  zoom2d: 1.0,
  pan2dX: 0,
  pan2dY: 0,
  dragging2d: false,
  dragging: false,
  lastX: 0,
  lastY: 0,
  stickerImages: new Map(),
  skinImage: null,
  environment: "studio_parametric_fallback",
  glbViewer: null,
  hasGlb: false,
};

const $ = (id) => document.getElementById(id);

function initEmptySlots() {
  state.slots = Array.from({ length: 5 }, (_, i) => ({
    slot: i,
    def_index: 0,
    name: "",
    image_url: "",
    rarity_color: "#3c4654",
    x_offset: [-0.62, -0.31, 0.0, 0.31, 0.62][i],
    y_offset: 0.0,
    rotation: 0.0,
    wear: 0.0,
    scale: 1.0,
    is_tournament: false,
  }));
}

function toast(msg) {
  const el = $("toast");
  el.textContent = msg;
  el.classList.remove("hidden");
  clearTimeout(window.__toastTimer);
  window.__toastTimer = setTimeout(() => el.classList.add("hidden"), 2600);
}

function addLog(tag, text, cls = "") {
  const log = $("comms-log");
  const div = document.createElement("div");
  div.className = `log-entry ${cls}`;
  div.innerHTML = `<span class="log-tag">${escapeHtml(tag)}</span>${escapeHtml(text)}`;
  log.appendChild(div);
  log.scrollTop = log.scrollHeight;
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

async function api(path, body = null) {
  const opts = body
    ? { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }
    : { method: "GET" };
  const res = await fetch(path, opts);
  return await res.json();
}

function updateGenBar() {
  const wid = state.activeWeaponId || 7;
  const pid = state.activeSkin ? parseInt(state.activeSkin.paint_index || "0", 10) || 0 : 0;
  const parts = ["!gen", wid, pid, state.seed || 0, state.floatVal.toFixed(4)];
  for (let i = 0; i < 5; i++) {
    const s = state.slots[i];
    if (s && s.def_index > 0) {
      parts.push(s.def_index, s.wear.toFixed(2));
    } else {
      parts.push(0, 0);
    }
  }
  $("gen-output").value = parts.join(" ");
}

function stickerLocalUrl(defIndex) {
  return defIndex > 0 ? `/api/sticker_png?def_index=${encodeURIComponent(defIndex)}` : "";
}

function normalizeSlots(rawSlots) {
  const list = Array.isArray(rawSlots) ? rawSlots : [];
  return [0, 1, 2, 3, 4].map((idx) => {
    const found = list.find((s) => s && s.slot === idx) || list[idx];
    if (found && typeof found === "object") {
      return {
        slot: idx,
        def_index: Number(found.def_index) || 0,
        name: found.name || "",
        image_url: found.image_url || "",
        rarity_color: found.rarity_color || "#3c4654",
        wear: Number(found.wear) || 0,
        scale: Number(found.scale) || 1,
        rotation: Number(found.rotation) || 0,
        x_offset: Number(found.x_offset) || 0,
        y_offset: Number(found.y_offset) || 0,
      };
    }
    return {
      slot: idx,
      def_index: 0,
      name: "",
      image_url: "",
      rarity_color: "#3c4654",
      wear: 0,
      scale: 1,
      rotation: 0,
      x_offset: 0,
      y_offset: 0,
    };
  });
}

function renderSlots() {
  state.slots = normalizeSlots(state.slots);
  const grid = $("slots-grid");
  grid.innerHTML = "";
  for (let i = 0; i < 5; i++) {
    const s = state.slots[i];
    const card = document.createElement("div");
    card.className = `slot-card ${state.selectedSlot === i ? "selected" : ""}`;
    card.style.borderBottomColor = s.def_index > 0 ? (s.rarity_color || "#5e98d9") : "#3c4654";
    card.onclick = (e) => {
      if (e.target.tagName === "INPUT" || e.target.tagName === "BUTTON") return;
      state.selectedSlot = i;
      $("target-slot-label").textContent = `ACTIVE SLOT: #${i}`;
      renderSlots();
    };

    const localUrl = stickerLocalUrl(s.def_index);
    const thumb = s.def_index > 0
      ? `<img src="${escapeHtml(localUrl)}" alt="" />`
      : `<span class="muted">EMPTY</span>`;

    card.innerHTML = `
      <div class="slot-head">
        <span>SLOT #${i}</span>
        ${s.def_index > 0 ? `<button class="btn btn-xs" data-clear="${i}" style="padding:1px 4px;font-size:8px">X</button>` : ""}
      </div>
      <div class="slot-thumb">${thumb}</div>
      <div class="slot-name" title="${escapeHtml(s.name)}">${escapeHtml(s.name || "—")}</div>
      <div class="slot-slider">
        <span>CND</span>
        <input type="range" min="0" max="1" step="0.01" value="${(1 - s.wear).toFixed(2)}" data-slot="${i}" data-field="condition" title="Sticker Condition (100% = fresh, lower = more scraped)" />
        <span>${Math.round((1 - s.wear) * 100)}%</span>
      </div>
      <div class="slot-slider">
        <span>X</span>
        <input type="range" min="-0.92" max="0.92" step="0.02" value="${s.x_offset}" data-slot="${i}" data-field="x_offset" />
        <span>${s.x_offset.toFixed(2)}</span>
      </div>
      <div class="slot-slider">
        <span>Y</span>
        <input type="range" min="-0.85" max="0.85" step="0.02" value="${s.y_offset}" data-slot="${i}" data-field="y_offset" />
        <span>${s.y_offset.toFixed(2)}</span>
      </div>
      <div class="slot-slider">
        <span>RT</span>
        <input type="range" min="-180" max="180" step="1" value="${s.rotation}" data-slot="${i}" data-field="rotation" />
        <span>${Math.round(s.rotation)}°</span>
      </div>
    `;
    grid.appendChild(card);
  }

  grid.querySelectorAll("button[data-clear]").forEach((btn) => {
    btn.onclick = () => {
      const idx = parseInt(btn.dataset.clear, 10);
      state.slots[idx] = {
        slot: idx, def_index: 0, name: "", image_url: "", rarity_color: "#3c4654",
        x_offset: [-0.62, -0.31, 0.0, 0.31, 0.62][idx], y_offset: 0, rotation: 0, wear: 0, scale: 1, is_tournament: false,
      };
      updateGenBar();
      renderSlots();
      draw3D();
      if (state.viewMode === "2d") refresh2DPreview();
    };
  });

  grid.querySelectorAll("input[type='range']").forEach((inp) => {
    inp.oninput = () => {
      const idx = parseInt(inp.dataset.slot, 10);
      const field = inp.dataset.field;
      const valSpan = inp.nextElementSibling;
      if (field === "condition") {
        const cond = parseFloat(inp.value);
        state.slots[idx].wear = Math.max(0, Math.min(1, 1 - cond));
        valSpan.textContent = `${Math.round(cond * 100)}%`;
      } else {
        state.slots[idx][field] = parseFloat(inp.value);
        if (field === "rotation") valSpan.textContent = `${Math.round(state.slots[idx][field])}°`;
        else valSpan.textContent = state.slots[idx][field].toFixed(2);
      }
      updateGenBar();
      draw3D();
      drawGlbStickers();
      if (state.viewMode === "2d") {
        clearTimeout(window.__r2dTimer);
        window.__r2dTimer = setTimeout(refresh2DPreview, 80);
      }
    };
    inp.onchange = () => {
      if (state.viewMode === "2d") refresh2DPreview();
    };
  });
}

function loadImageCached(url) {
  if (!url) return null;
  if (state.stickerImages.has(url)) return state.stickerImages.get(url);
  const img = new Image();
  img.onload = () => {
    draw3D();
    drawGlbStickers();
  };
  img.src = url;
  state.stickerImages.set(url, img);
  return img;
}

// Stickers are now rendered directly inside GlbViewer as true 3D depth-tested WebGL quads (zero billboarding!).
function drawGlbStickers() {
  const overlay = $("canvas-glb-stickers");
  if (overlay) overlay.classList.add("hidden");
  if (state.glbViewer && state.hasGlb) {
    state.glbViewer.setStickers(state.slots);
  }
}

// Render the real CS2 weapon skin PNG + real sticker PNGs from ./assets/png/ cache in a studio viewport
function draw3D() {
  const canvas = $("canvas-3d");
  const ctx = canvas.getContext("2d");
  const w = canvas.width;
  const h = canvas.height;
  ctx.clearRect(0, 0, w, h);

  // Clean CS2 dark inspect backdrop (no floor grid)
  const grad = ctx.createLinearGradient(0, 0, 0, h);
  grad.addColorStop(0, "#17191c");
  grad.addColorStop(1, "#0d0e10");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, w, h);

  const cx = w * 0.5;
  const cosY = Math.cos(state.yaw);
  const scale = state.zoom;

  // Draw the REAL CS2 weapon skin PNG from local Rust cache (/api/skin_png)
  if (state.skinImage && state.skinImage.complete && state.skinImage.naturalWidth > 0) {
    ctx.save();
    ctx.translate(cx, h * 0.46);
    const sx = Math.max(0.28, Math.abs(cosY)) * (cosY >= 0 ? 1 : -1);
    const skewY = Math.sin(state.pitch) * 0.14;
    ctx.transform(sx * scale, skewY * scale, 0, scale * (1 - Math.abs(state.pitch) * 0.08), 0, 0);
    ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
    ctx.shadowBlur = 24;
    ctx.shadowOffsetY = 12;
    const maxW = w * 0.78;
    const maxH = h * 0.72;
    const fit = Math.min(maxW / state.skinImage.naturalWidth, maxH / state.skinImage.naturalHeight);
    const iw = state.skinImage.naturalWidth * fit;
    const ih = state.skinImage.naturalHeight * fit;
    ctx.drawImage(state.skinImage, -iw / 2, -ih / 2, iw, ih);

    // Project REAL CS2 sticker PNGs directly onto the weapon receiver plane
    for (let i = 0; i < 5; i++) {
      const s = state.slots[i];
      if (!s || s.def_index <= 0) continue;
      const img = loadImageCached(stickerLocalUrl(s.def_index));
      if (!img || !img.complete || img.naturalWidth === 0) continue;

      const wx = s.x_offset * (iw * 0.34);
      const wy = -ih * 0.08 + s.y_offset * (ih * 0.16);
      const sz = ih * 0.24 * s.scale;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.35)";
      ctx.shadowBlur = 6;
      ctx.shadowOffsetY = 2;
      ctx.translate(wx, wy);
      ctx.rotate((s.rotation * Math.PI) / 180);
      ctx.globalAlpha = Math.max(0.32, 1.0 - s.wear * 0.38);
      ctx.drawImage(img, -sz / 2, -sz / 2, sz, sz);
      ctx.restore();
    }
    ctx.restore();
  } else {
    ctx.save();
    ctx.fillStyle = "rgba(228, 174, 57, 0.85)";
    ctx.font = "700 12px monospace";
    ctx.textAlign = "center";
    ctx.fillText("LOADING CS2 SKIN PNG FROM API CACHE...", cx, h * 0.46);
    ctx.restore();
  }

  // Subtle corner accent
  ctx.fillStyle = "rgba(228,174,57,0.7)";
  ctx.fillRect(10, 10, 26, 2);
}

function drawPoly(ctx, pts) {
  ctx.beginPath();
  ctx.moveTo(pts[0].x, pts[0].y);
  for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
  ctx.closePath();
  ctx.fill();
}

function shadeHex(hex, amt) {
  const n = parseInt(hex.slice(1), 16);
  const r = Math.min(255, Math.max(0, (n >> 16) + amt));
  const g = Math.min(255, Math.max(0, ((n >> 8) & 0xff) + amt));
  const b = Math.min(255, Math.max(0, (n & 0xff) + amt));
  return `rgb(${r},${g},${b})`;
}

function getWeaponSilhouette(weaponId) {
  // Subtle parametric shapes keyed by CS2 weapon_id
  if ([1, 4, 3, 30, 32, 36, 61].includes(weaponId)) {
    // Pistol silhouette
    return [
      { x0: -95, y0: -38, x1: 95, y1: -2, d: 14, color: "#343b45" },
      { x0: -78, y0: -2, x1: -22, y1: 66, d: 12, color: "#282e36" },
    ];
  }
  if (weaponId === 9 || weaponId === 40) {
    // Sniper silhouette
    return [
      { x0: -260, y0: -18, x1: -115, y1: 24, d: 14, color: "#2c3430" },
      { x0: -115, y0: -28, x1: 110, y1: 18, d: 16, color: "#39443f" },
      { x0: -48, y0: -56, x1: 58, y1: -28, d: 10, color: "#20252a" },
      { x0: 110, y0: -14, x1: 280, y1: -2, d: 8, color: "#232830" },
    ];
  }
  // Rifle / SMG silhouette
  return [
    { x0: -245, y0: -14, x1: -115, y1: 28, d: 14, color: "#2f2a26" },
    { x0: -115, y0: -28, x1: 115, y1: 18, d: 16, color: "#343c46" },
    { x0: -18, y0: 18, x1: 28, y1: 78, d: 11, color: "#242a32" },
    { x0: 115, y0: -18, x1: 255, y1: -4, d: 8, color: "#272d36" },
  ];
}

async function refresh2DPreview() {
  // Always render the 2D Flat Weapon view directly from the 3D WebGL 2 scene at 1920x1080
  // so positions, wrapping, scraping, rotation, and lighting match 3D 1:1!
  if (state.hasGlb && state.glbViewer) {
    state.glbViewer.setStickers(state.slots);
    const dataUrl = state.glbViewer.captureFixed2D(1920, 1080);
    if (dataUrl) {
      $("preview-2d").src = dataUrl;
      return;
    }
  }
  const payload = {
    weapon_id: state.activeWeaponId,
    skin_id: state.activeSkin?.id || "",
    stickers: state.slots.filter((s) => s.def_index > 0),
  };
  const res = await api("/api/render_2d", payload);
  if (res.ok && res.image_data_url) {
    $("preview-2d").src = res.image_data_url;
  }
}

async function selectWeapon(weaponId) {
  const changed = state.activeWeaponId !== weaponId;
  state.activeWeaponId = weaponId;
  state.skinImage = null;
  if (changed) {
    initEmptySlots();
    renderSlots();
    updateGenBar();
    drawGlbStickers();
  }
  if (state.glbViewer) {
    state.glbViewer.setWeaponId(weaponId);
    state.glbViewer.setAlbedoUrl(null);
    state.glbViewer.setSkinFinish(null, 0.0);
    if (changed) state.glbViewer.setStickers([]);
  }
  const w = state.weapons.find((x) => x.weapon_id === weaponId);
  $("hud-weapon").textContent = w ? w.name.toUpperCase() : `WEAPON ${weaponId}`;

  // Load VPK GLB status FIRST; auto-extract missing weapon .glb if CS2 VPK is detected
  let vpk = await api(`/api/vpk_status?weapon_id=${weaponId}`);
  if (vpk && !vpk.has_extracted_model && vpk.cs2_vpk_path) {
    $("hud-hint").textContent = "EXTRACTING 3D MESH FROM CS2 VPK...";
    const ext = await api("/api/extract_vpk", { weapon_id: weaponId });
    if (ext && ext.ok) {
      vpk = await api(`/api/vpk_status?weapon_id=${weaponId}`);
    }
  }
  state.environment = vpk.environment;
  if ($("env-badge")) $("env-badge").textContent = vpk.has_extracted_model ? "CS2 GLB 3D" : "CS2 API PNG";
  await updateGlbState(vpk);

  const res = await api(`/api/skins?weapon_id=${weaponId}`);
  const allSkins = res.skins || [];
  const defaultSkin = {
    id: `default_${weaponId}`,
    name: `${w ? w.name : "Weapon"} | Default (Vanilla)`,
    paint_index: "0",
    pattern: null,
    rarity: { name: "Stock", color: "#b0c3d9" },
    legacy_model: false,
  };
  if (state.invLocked && state.inventoryItems && state.inventoryItems.length > 0) {
    const allowedIds = new Set(
      state.inventoryItems
        .filter((it) => it.included !== false && !it.is_sticker && it.weapon_id === weaponId && it.skin_id)
        .map((it) => it.skin_id)
    );
    const hasAnyOwnedSkins = state.inventoryItems.some(
      (it) => it.included !== false && !it.is_sticker && it.weapon_id > 0
    );
    if (allowedIds.size > 0) {
      state.skins = allSkins.filter((s) => allowedIds.has(s.id));
    } else if (!hasAnyOwnedSkins) {
      // Sticker-only inventory (0 weapon skins): allow Default/Vanilla gun
      state.skins = [defaultSkin, ...allSkins];
    } else {
      state.skins = [defaultSkin, ...allSkins];
    }
  } else {
    state.skins = [...allSkins, defaultSkin];
  }
  const sel = $("select-skin");
  sel.innerHTML = "";
  for (const s of state.skins) {
    const opt = document.createElement("option");
    opt.value = s.id;
    opt.textContent = s.name;
    sel.appendChild(opt);
  }
  if (state.skins.length > 0) {
    await selectSkin(state.skins[0]);
  }
  syncCanvasSizes();
}

function populateWeaponDropdown() {
  const wSel = $("select-weapon");
  if (!wSel || !state.weapons) return;
  let list = state.weapons;
  if (state.invLocked && state.inventoryItems && state.inventoryItems.length > 0) {
    const allowedWids = new Set(
      state.inventoryItems
        .filter((it) => it.included !== false && !it.is_sticker && it.weapon_id > 0)
        .map((it) => it.weapon_id)
    );
    if (allowedWids.size > 0) {
      list = state.weapons.filter((w) => allowedWids.has(w.weapon_id));
    }
  }
  wSel.innerHTML = "";
  for (const w of list) {
    const opt = document.createElement("option");
    opt.value = String(w.weapon_id);
    opt.textContent = `${w.name} (${w.skin_count})`;
    wSel.appendChild(opt);
  }
  if (list.some((w) => w.weapon_id === state.activeWeaponId)) {
    wSel.value = String(state.activeWeaponId);
  } else if (list.length > 0) {
    wSel.value = String(list[0].weapon_id);
  }
}

async function updateGlbState(vpk) {
  if (vpk && vpk.has_extracted_model && vpk.model_url && window.GlbViewer) {
    if (!state.glbViewer) {
      state.glbViewer = new window.GlbViewer($("canvas-glb"));
      state.glbViewer.onMapCamChange = (info) => {
        const el = $("hud-mapcam");
        if (!el) return;
        const txt = `${info.map}: [${info.pos.map((v) => v.toFixed(2)).join(", ")}] yaw=${info.yaw.toFixed(2)} pitch=${info.pitch.toFixed(2)} fov=${info.fov.toFixed(1)}`;
        el.textContent = txt;
        el.dataset.copy = txt;
      };
      const bsel = $("select-backdrop");
      state.glbViewer.setBackdrop(bsel ? bsel.value : "dust2");
    }
    const ok = await state.glbViewer.load(vpk.model_url);
    state.hasGlb = ok;
    if (ok) {
      requestAnimationFrame(() => {
        if (!state.glbViewer) return;
        state.glbViewer.setWeaponId(state.activeWeaponId);
        state.glbViewer.setWeaponFloat(state.floatVal);
        if (state.activeSkin) state.glbViewer.setLegacyModel(Boolean(state.activeSkin.legacy_model));
        state.glbViewer.setStickers(state.slots);
        state.glbViewer.resize();
        state.glbViewer.render();
      });
      if (state.viewMode === "3d") {
        $("canvas-glb").classList.remove("hidden");
        $("canvas-3d").classList.add("hidden");
        $("hud-hint").textContent = "LEFT DRAG: ORBIT • RIGHT DRAG: PAN • SCROLL: ZOOM";
      }
      return;
    }
  }
  state.hasGlb = false;
  $("canvas-glb").classList.add("hidden");
  if (state.viewMode === "3d") {
    $("canvas-3d").classList.remove("hidden");
    $("hud-hint").textContent = "CS2 API PNG • DRAG TO TILT • CLICK EXTRACT VPK FOR 3D MESH";
    requestAnimationFrame(() => {
      syncCanvasSizes();
      draw3D();
    });
  }
}

function sampleDominantRgb(img) {
  try {
    const c = document.createElement("canvas");
    c.width = 48;
    c.height = 24;
    const ctx = c.getContext("2d");
    ctx.drawImage(img, 0, 0, 48, 24);
    const data = ctx.getImageData(0, 0, 48, 24).data;
    let r = 0, g = 0, b = 0, wsum = 0;
    for (let i = 0; i < data.length; i += 4) {
      const a = data[i + 3];
      if (a < 40) continue;
      const pr = data[i], pg = data[i + 1], pb = data[i + 2];
      const mx = Math.max(pr, pg, pb), mn = Math.min(pr, pg, pb);
      const sat = mx > 0 ? (mx - mn) / mx : 0;
      const w = (a / 255) * (0.25 + sat * 2.0);
      r += pr * w; g += pg * w; b += pb * w; wsum += w;
    }
    if (wsum > 0) return [r / wsum, g / wsum, b / wsum];
  } catch (_) {}
  return [180, 180, 180];
}

function syncCanvasSizes() {
  const c2d = $("canvas-3d");
  if (c2d) {
    const rect = c2d.getBoundingClientRect();
    if (rect.width > 10 && rect.height > 10) {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const w = Math.round(rect.width * dpr);
      const h = Math.round(rect.height * dpr);
      if (c2d.width !== w || c2d.height !== h) {
        c2d.width = w;
        c2d.height = h;
      }
    }
  }
  if (state.glbViewer) {
    state.glbViewer.resize();
    if (state.hasGlb && state.viewMode === "3d") state.glbViewer.render();
  }
  if (!state.hasGlb && state.viewMode === "3d") draw3D();
}

async function selectSkin(skin) {
  state.activeSkin = skin;
  $("select-skin").value = skin.id;
  const rarity = skin.rarity?.name || "Consumer Grade";
  const rColor = skin.rarity?.color || "#b0c3d9";
  $("inspect-rarity-label").textContent = rarity;
  $("inspect-rarity-label").style.color = rColor;
  $("hud-weapon").textContent = skin.name.toUpperCase();

  const reqSkinId = skin.id;
  if (state.glbViewer) {
    state.glbViewer.setLegacyModel(Boolean(skin.legacy_model));
  }
  if (reqSkinId.startsWith("default_")) {
    state.skinImage = null;
    if (state.glbViewer && state.hasGlb) {
      state.glbViewer.setAlbedoUrl(null);
      state.glbViewer.setPaintkitInfo(null);
      state.glbViewer.setSkinFinish(null, 0.0);
      state.glbViewer.render();
    } else {
      draw3D();
    }
    updateGenBar();
    return;
  }
  const img = new Image();
  img.onload = () => {
    if (!state.activeSkin || state.activeSkin.id !== reqSkinId) return;
    state.skinImage = img;
    if (state.glbViewer && state.hasGlb) {
      const patternId = skin.pattern?.id || "";
      if (patternId) {
        state.glbViewer.setSkinFinish(sampleDominantRgb(img), 0.35);
        const key = `${state.activeWeaponId}:${patternId}`;
        if (!state.paintkitCache) state.paintkitCache = new Map();
        if (state.paintkitCache.has(key)) {
          state.glbViewer.setPaintkitInfo(state.paintkitCache.get(key));
        } else {
          api(`/api/paintkit_info?pattern_id=${encodeURIComponent(patternId)}&weapon_id=${encodeURIComponent(state.activeWeaponId)}`).then((r) => {
            if (!state.activeSkin || state.activeSkin.id !== reqSkinId) return;
            if (r && r.ok && r.info) {
              state.paintkitCache.set(key, r.info);
              state.glbViewer.setPaintkitInfo(r.info);
            } else {
              state.glbViewer.setPaintkitInfo(null);
            }
          });
        }
      } else {
        state.glbViewer.setPaintkitInfo(null);
        state.glbViewer.setSkinFinish(sampleDominantRgb(img), 0.45);
      }
    }
    syncCanvasSizes();
    draw3D();
  };
  img.src = `/api/skin_png?skin_id=${encodeURIComponent(skin.id)}`;
  updateGenBar();
  if (state.viewMode === "2d") refresh2DPreview();
}

async function searchStickers() {
  const q = $("sticker-search").value.trim().toLowerCase();
  const box = $("sticker-results");
  box.innerHTML = "";
  let list = [];
  if (state.invLocked) {
    const owned = (state.inventoryItems || []).filter(
      (it) => it.included !== false && it.is_sticker && it.def_index
    );
    const filtered = owned.filter((it) => !q || it.skin.toLowerCase().includes(q));
    if (filtered.length === 0) {
      box.innerHTML = `<span class="muted" style="padding:4px 6px;">INV LOCK: ${owned.length === 0 ? "0 owned stickers in loaded inventory" : "no matching owned stickers"}</span>`;
      return;
    }
    list = filtered.slice(0, 18).map((it) => ({
      def_index: it.def_index,
      name: `Sticker | ${it.skin}`,
      image: "",
      rarity: { color: it.rarity_color || "#4b69ff" },
      tournament: null,
    }));
  } else {
    const res = await api(`/api/stickers?q=${encodeURIComponent(q)}&limit=18`);
    list = res.stickers || [];
  }
  for (const st of list) {
    const chip = document.createElement("button");
    chip.className = "sticker-chip";
    chip.style.borderBottomColor = st.rarity?.color || "#4b69ff";
    chip.innerHTML = `<img src="${escapeHtml(stickerLocalUrl(st.def_index))}" alt="" /><span>${escapeHtml(st.name.replace("Sticker | ", ""))}</span>`;
    chip.onclick = () => {
      const idx = state.selectedSlot;
      const isTourn = Boolean(st.tournament);
      state.slots[idx] = {
        slot: idx,
        def_index: parseInt(st.def_index, 10) || 0,
        name: st.name,
        image_url: st.image,
        rarity_color: st.rarity?.color || "#4b69ff",
        x_offset: state.slots[idx].x_offset,
        y_offset: state.slots[idx].y_offset,
        rotation: state.slots[idx].rotation,
        wear: isTourn && state.mode === "SHOWCASE" ? 0.78 : 0.0,
        scale: 1.0,
        is_tournament: isTourn,
      };
      state.selectedSlot = (idx + 1) % 5;
      $("target-slot-label").textContent = `ACTIVE SLOT: #${state.selectedSlot}`;
      updateGenBar();
      renderSlots();
      draw3D();
      if (state.viewMode === "2d") refresh2DPreview();
    };
    box.appendChild(chip);
  }
}

async function runCraft() {
  const prompt = $("user-prompt").value.trim();
  if (!prompt) {
    toast("Enter a craft prompt first");
    return;
  }
  $("user-prompt").value = "";
  const steps = Math.max(1, Math.min(12, parseInt($("vlm-steps").value, 10) || 4));
  $("btn-craft").disabled = true;
  addLog(`USER [${state.mode}]`, prompt, "user");

  // Live "AI is thinking / steering..." pulsing indicator in comms log
  const typingEl = document.createElement("div");
  typingEl.className = "typing-entry";
  typingEl.innerHTML = `<div class="typing-dots"><span></span><span></span><span></span></div><span>VLM STEERING (${escapeHtml(state.mode)}) • ANALYZING RECEIVER BOUNDS...</span>`;
  $("comms-log").appendChild(typingEl);
  $("comms-log").scrollTop = $("comms-log").scrollHeight;

  try {
    const res = await api("/api/craft", {
      weapon_id: state.activeWeaponId,
      skin_id: state.activeSkin?.id || "",
      mode: state.mode,
      user_prompt: prompt,
      system_prompt: state.customPrompts[state.mode] || state.profiles[state.mode]?.system_prompt || "",
      steps,
      existing_slots: [],
      use_inventory: Boolean(state.invLocked),
    });
    typingEl.remove();

    if (!res.ok) {
      addLog("ERROR", res.error || "Craft failed", "err");
      toast("Craft failed");
    } else {
      if (res.selected_float != null) {
        state.floatVal = res.selected_float;
        $("input-float").value = state.floatVal;
        $("float-readout").textContent = state.floatVal.toFixed(4);
        if (state.glbViewer && state.hasGlb) state.glbViewer.setWeaponFloat(state.floatVal);
      }
      if (res.selected_weapon_id && res.selected_skin_id &&
          (res.selected_weapon_id !== state.activeWeaponId || res.selected_skin_id !== state.activeSkin?.id)) {
        if (res.selected_weapon_id !== state.activeWeaponId) {
          $("select-weapon").value = String(res.selected_weapon_id);
          await selectWeapon(res.selected_weapon_id);
        }
        const matched = state.skins.find((s) => s.id === res.selected_skin_id);
        if (matched) await selectSkin(matched);
      }
      state.slots = normalizeSlots(res.slots || state.slots);
      if (state.glbViewer && state.hasGlb) state.glbViewer.setStickers(state.slots);
      updateGenBar();
      renderSlots();
      draw3D();
      drawGlbStickers();
      if (state.viewMode === "2d") refresh2DPreview();
      for (const entry of res.logs || []) {
        addLog("VLM", entry, "vlm");
      }
      toast(`${state.mode} craft complete`);
    }
  } catch (err) {
    typingEl.remove();
    addLog("ERROR", String(err), "err");
  } finally {
    $("btn-craft").disabled = false;
  }
}

async function saveCurrentSkin() {
  if (state.hasGlb && state.glbViewer) state.glbViewer.render();
  const canvas = (state.hasGlb && $("canvas-glb")) ? $("canvas-glb") : $("canvas-3d");
  const thumbDataUrl = canvas.toDataURL("image/png");
  const payload = {
    title: `${state.activeSkin?.name || "Weapon"} (${state.mode})`,
    weapon_id: state.activeWeaponId,
    weapon_name: state.weapons.find((w) => w.weapon_id === state.activeWeaponId)?.name || "Weapon",
    skin_id: state.activeSkin?.id || "",
    skin_name: state.activeSkin?.name || "Default",
    paint_index: parseInt(state.activeSkin?.paint_index || "0", 10) || 0,
    rarity_color: state.activeSkin?.rarity?.color || "#5e98d9",
    float_val: state.floatVal,
    pattern_seed: state.seed,
    craft_mode: state.mode,
    gen_command: $("gen-output").value,
    stickers: state.slots.filter((s) => s.def_index > 0),
    user_prompt: $("user-prompt").value.trim(),
    thumbnail_data_url: thumbDataUrl,
  };
  const res = await api("/api/library/save", payload);
  if (res.ok) {
    $("lib-count").textContent = res.count ?? $("lib-count").textContent;
    toast("Saved craft to ./library/");
    addLog("LIBRARY", `Saved "${payload.title}"`, "");
  } else {
    toast("Save failed");
  }
}

async function openLibrary() {
  const res = await api("/api/library/list");
  const grid = $("library-grid");
  grid.innerHTML = "";
  const crafts = res.crafts || [];
  $("lib-count").textContent = crafts.length;
  if (crafts.length === 0) {
    grid.innerHTML = `<div class="muted" style="padding:20px;">No saved crafts yet. Click SAVE SKIN to store a craft locally.</div>`;
  }
  for (const c of crafts) {
    const card = document.createElement("div");
    card.className = "lib-card";
    card.style.borderBottomColor = c.rarity_color || "#5e98d9";
    card.innerHTML = `
      <div style="position:relative;">
        <img src="/library/${encodeURIComponent(c.thumbnail_file)}" alt="" />
        <button class="lib-del-btn" type="button" title="Delete saved craft">DELETE</button>
      </div>
      <div class="lib-meta">
        <div class="lib-title">${escapeHtml(c.title)}</div>
        <div class="lib-sub">${escapeHtml(c.craft_mode)} • F:${Number(c.float_val).toFixed(4)} • S:${c.pattern_seed}</div>
      </div>
    `;
    const delBtn = card.querySelector(".lib-del-btn");
    delBtn.onclick = async (ev) => {
      ev.stopPropagation();
      const dr = await api("/api/library/delete", { id: c.id });
      if (dr && dr.ok) {
        $("lib-count").textContent = dr.count ?? "0";
        toast("Deleted saved craft");
        openLibrary();
      } else {
        toast("Delete failed");
      }
    };
    card.onclick = async () => {
      await selectWeapon(c.weapon_id);
      const foundSkin = state.skins.find((s) => s.id === c.skin_id);
      if (foundSkin) await selectSkin(foundSkin);
      state.floatVal = c.float_val;
      state.seed = c.pattern_seed;
      $("input-float").value = state.floatVal;
      $("float-readout").textContent = state.floatVal.toFixed(4);
      $("input-seed").value = state.seed;
      setMode(c.craft_mode);
      initEmptySlots();
      for (const s of c.stickers || []) {
        if (s.slot >= 0 && s.slot < 5) state.slots[s.slot] = s;
      }
      updateGenBar();
      renderSlots();
      draw3D();
      $("library-modal").classList.add("hidden");
      toast(`Loaded ${c.title}`);
    };
    grid.appendChild(card);
  }
  $("library-modal").classList.remove("hidden");
}

function setMode(mode) {
  state.mode = mode;
  document.body.dataset.mode = mode;
  document.querySelectorAll(".mode-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.mode === mode);
  });
  $("prompt-mode-badge").textContent = mode;
  $("sys-prompt-editor").value = state.customPrompts[mode] || state.profiles[mode]?.system_prompt || "";
}

function bindEvents() {
  document.querySelectorAll(".mode-btn").forEach((b) => {
    b.onclick = () => setMode(b.dataset.mode);
  });
  $("btn-reset-prompt").onclick = () => {
    delete state.customPrompts[state.mode];
    $("sys-prompt-editor").value = state.profiles[state.mode]?.system_prompt || "";
    toast(`Reset ${state.mode} system prompt`);
  };
  $("btn-apply-prompt").onclick = () => {
    state.customPrompts[state.mode] = $("sys-prompt-editor").value;
    toast(`Updated ${state.mode} side system prompt`);
  };
  $("btn-new-skin").onclick = () => {
    initEmptySlots();
    state.floatVal = 0.01;
    state.seed = 0;
    $("input-float").value = 0.01;
    $("float-readout").textContent = "0.0100";
    $("input-seed").value = 0;
    updateGenBar();
    renderSlots();
    draw3D();
    if (state.viewMode === "2d") refresh2DPreview();
    toast("Started clean skin canvas");
  };
  $("btn-save-skin").onclick = saveCurrentSkin;
  $("btn-open-library").onclick = openLibrary;
  $("btn-close-library").onclick = () => $("library-modal").classList.add("hidden");
  $("btn-copy-gen").onclick = () => {
    navigator.clipboard.writeText($("gen-output").value);
    toast("Copied !gen command — paste in CS2 inspect server chat");
  };
  $("btn-copy-g").onclick = () => {
    const cmd = $("gen-output").value.replace(/^!gen\b/, "!g");
    navigator.clipboard.writeText(cmd);
    toast("Copied !g command for CS2Inspects / Epidemic servers");
  };
  $("btn-save-pngs").onclick = async () => {
    const res = await api("/api/save_pngs", {
      weapon_id: state.activeWeaponId,
      skin_id: state.activeSkin?.id || "",
      stickers: state.slots.filter((s) => s.def_index > 0),
    });
    if (res.ok) {
      toast(`Saved PNGs to ${res.path}`);
      addLog("EXPORT", `Saved 2D & UV PNGs to ${res.path}`);
    } else toast(res.error || "Export failed");
  };
  $("btn-extract-glb").onclick = async () => {
    addLog("VPK", `Extracting weapon_id=${state.activeWeaponId} via Source2Viewer-CLI...`);
    const res = await api("/api/extract_vpk", { weapon_id: state.activeWeaponId });
    if (res.ok) {
      if ($("env-badge")) $("env-badge").textContent = "CS2 GLB 3D";
      addLog("VPK", `Extracted ${res.path}`);
      const vpk = await api(`/api/vpk_status?weapon_id=${state.activeWeaponId}`);
      await updateGlbState(vpk);
      toast("Real CS2 3D GLB loaded");
    } else {
      addLog("VPK", res.error || "Extraction failed (using studio fallback)", "err");
      toast("Extraction failed");
    }
  };
  $("btn-restart-vlm").onclick = async () => {
    const res = await api("/api/vlm_restart", {});
    addLog("VLM", res.ok ? "Sidecar restarted." : `Restart failed: ${res.error}`, res.ok ? "" : "err");
  };
  $("btn-craft").onclick = runCraft;
  $("user-prompt").onkeydown = (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      runCraft();
    }
  };
  $("btn-search-stickers").onclick = searchStickers;
  $("sticker-search").onkeydown = (e) => {
    if (e.key === "Enter") searchStickers();
  };
  $("select-weapon").onchange = (e) => selectWeapon(parseInt(e.target.value, 10));
  const bsel = $("select-backdrop");
  if (bsel) {
    bsel.onchange = (e) => {
      const name = e.target.value;
      if (state.glbViewer) state.glbViewer.setBackdrop(name);
      toast(`Backdrop: ${name.replace("_", " ").toUpperCase()}`);
    };
  }
  $("select-skin").onchange = (e) => {
    const s = state.skins.find((x) => x.id === e.target.value);
    if (s) selectSkin(s);
  };
  $("input-float").oninput = (e) => {
    state.floatVal = parseFloat(e.target.value);
    $("float-readout").textContent = state.floatVal.toFixed(4);
    if (state.glbViewer) state.glbViewer.setWeaponFloat(state.floatVal);
    updateGenBar();
  };
  $("input-seed").oninput = (e) => {
    state.seed = parseInt(e.target.value || "0", 10) || 0;
    updateGenBar();
  };

  $("view-3d").onclick = () => {
    state.viewMode = "3d";
    $("view-3d").classList.add("active");
    $("view-2d").classList.remove("active");
    if ($("view-inventory")) $("view-inventory").classList.remove("active");
    if ($("inventory-pane")) $("inventory-pane").classList.add("hidden");
    if ($("viewport-hud")) $("viewport-hud").classList.remove("hidden");
    document.querySelector(".viewport-actions")?.classList.remove("hidden");
    $("preview-2d").classList.add("hidden");
    if (state.hasGlb && state.glbViewer) {
      $("canvas-glb").classList.remove("hidden");
      $("canvas-glb-stickers").classList.remove("hidden");
      $("canvas-3d").classList.add("hidden");
      $("hud-hint").textContent = "LEFT DRAG: ORBIT • RIGHT DRAG: PAN • SCROLL: ZOOM";
      state.glbViewer.render();
      drawGlbStickers();
    } else {
      $("canvas-glb").classList.add("hidden");
      $("canvas-glb-stickers").classList.add("hidden");
      $("canvas-3d").classList.remove("hidden");
      $("hud-hint").textContent = "CS2 API PNG • DRAG TO TILT • CLICK EXTRACT VPK FOR 3D MESH";
      draw3D();
    }
  };
  $("view-2d").onclick = () => {
    state.viewMode = "2d";
    $("view-2d").classList.add("active");
    $("view-3d").classList.remove("active");
    if ($("view-inventory")) $("view-inventory").classList.remove("active");
    if ($("inventory-pane")) $("inventory-pane").classList.add("hidden");
    if ($("viewport-hud")) $("viewport-hud").classList.remove("hidden");
    document.querySelector(".viewport-actions")?.classList.remove("hidden");
    $("canvas-glb").classList.add("hidden");
    $("canvas-glb-stickers").classList.add("hidden");
    $("canvas-3d").classList.add("hidden");
    $("preview-2d").classList.remove("hidden");
    $("hud-hint").textContent = "RUST 2D COMPOSITOR + SCRAPE MASK";
    refresh2DPreview();
  };
  if ($("view-inventory")) {
    $("view-inventory").onclick = () => {
      state.viewMode = "inventory";
      $("view-inventory").classList.add("active");
      $("view-3d").classList.remove("active");
      $("view-2d").classList.remove("active");
      document.querySelector(".viewport-actions")?.classList.add("hidden");
      $("canvas-glb").classList.add("hidden");
      $("canvas-glb-stickers").classList.add("hidden");
      $("canvas-3d").classList.add("hidden");
      $("preview-2d").classList.add("hidden");
      if ($("viewport-hud")) $("viewport-hud").classList.add("hidden");
      if ($("inventory-pane")) $("inventory-pane").classList.remove("hidden");
      loadCurrentInventory();
    };
  }

  // Steam Inventory handlers (stickers first, highlight on/off per entry, file import, dropdown lock)
  const syncInvLockUi = async () => {
    const btn = $("btn-inv-lock");
    if (btn) {
      btn.textContent = state.invLocked ? "INV LOCK: ON" : "INV LOCK: OFF";
      btn.classList.toggle("inv-locked", Boolean(state.invLocked));
    }
    populateWeaponDropdown();
    const wSel = $("select-weapon");
    const targetWid = wSel && wSel.value ? parseInt(wSel.value, 10) : state.activeWeaponId;
    if (targetWid) {
      await selectWeapon(targetWid);
    }
  };

  if ($("btn-inv-lock")) {
    $("btn-inv-lock").onclick = async () => {
      state.invLocked = !state.invLocked;
      await syncInvLockUi();
      toast(state.invLocked ? "Dropdowns & AI locked to included inventory" : "Inventory lock disabled (full catalog)");
    };
  }

  const renderInventoryGrid = () => {
    const grid = $("inv-grid");
    if (!grid) return;
    const q = ($("inv-filter")?.value || "").trim().toLowerCase();
    const allWithIdx = (state.inventoryItems || []).map((it, idx) => ({ it, idx }));
    // Ensure stickers show first, then weapons
    allWithIdx.sort((a, b) => {
      if (a.it.is_sticker !== b.it.is_sticker) return a.it.is_sticker ? -1 : 1;
      return 0;
    });
    const shown = allWithIdx.filter(({ it }) => {
      if (!q) return true;
      return (
        it.weapon.toLowerCase().includes(q) ||
        it.skin.toLowerCase().includes(q) ||
        it.rarity.toLowerCase().includes(q) ||
        it.collection.toLowerCase().includes(q)
      );
    });
    const incCount = (state.inventoryItems || []).filter((it) => it.included !== false).reduce((a, it) => a + (it.count || 1), 0);
    const totalCount = (state.inventoryItems || []).reduce((acc, it) => acc + (it.count || 1), 0);
    if ($("inv-summary")) {
      $("inv-summary").textContent = `INDEXED: ${state.inventoryLabel || "NONE"} • ${incCount}/${totalCount} INCLUDED • STICKERS FIRST • CLICK ON/OFF TO HIGHLIGHT/EXCLUDE`;
    }
    grid.innerHTML = "";
    for (const { it, idx } of shown) {
      const isInc = it.included !== false;
      const card = document.createElement("div");
      card.className = `inv-card ${isInc ? "included" : "excluded"}`;
      card.style.borderBottomColor = it.rarity_color || "#5e98d9";
      const prefix = it.stattrak ? "StatTrak™ " : "";
      const wearTag = it.wear ? ` (${it.wear})` : "";
      const qtyTag = it.count > 1 ? `x${it.count}` : "";
      const iconUrl = (it.is_sticker && it.def_index)
        ? stickerLocalUrl(it.def_index)
        : (it.skin_id ? `/api/skin_png?skin_id=${encodeURIComponent(it.skin_id)}` : "");
      card.innerHTML = `
        <div class="inv-card-top">
          <span>${escapeHtml(prefix + it.weapon)}</span>
          <span style="display:flex;align-items:center;gap:6px;">
            <span class="gold">${escapeHtml(qtyTag)}</span>
            <button class="inv-card-toggle" type="button">${isInc ? "ON" : "OFF"}</button>
          </span>
        </div>
        <div class="inv-card-thumb">
          ${iconUrl ? `<img src="${escapeHtml(iconUrl)}" loading="lazy" alt="" />` : `<span class="muted">—</span>`}
        </div>
        <div class="inv-card-sub">${escapeHtml(it.skin + wearTag)}</div>
        <div class="inv-card-meta">
          <span>${escapeHtml(it.rarity)}</span>
          <span>${escapeHtml(it.collection)}</span>
        </div>
      `;
      const tglBtn = card.querySelector(".inv-card-toggle");
      tglBtn.onclick = async (ev) => {
        ev.stopPropagation();
        const nextVal = !(it.included !== false);
        it.included = nextVal;
        const r = await api("/api/inventory/toggle", { index: idx, included: nextVal });
        if (r && r.ok && r.items) state.inventoryItems = r.items;
        renderInventoryGrid();
        if (state.invLocked) await syncInvLockUi();
      };
      card.onclick = async () => {
        if (it.is_sticker && it.def_index) {
          state.slots[state.selectedSlot] = {
            ...state.slots[state.selectedSlot],
            def_index: it.def_index,
            name: `Sticker | ${it.skin}`,
            wear: 0,
          };
          renderSlots();
          if (state.glbViewer) state.glbViewer.setStickers(state.slots);
          $("view-3d").click();
          return;
        }
        if (it.weapon_id > 0) {
          $("view-3d").click();
          const wearToFloat = { FN: 0.03, MW: 0.10, FT: 0.22, WW: 0.40, BS: 0.65 };
          if (it.wear && wearToFloat[it.wear.toUpperCase()]) {
            state.floatVal = wearToFloat[it.wear.toUpperCase()];
            $("input-float").value = state.floatVal;
            $("float-readout").textContent = state.floatVal.toFixed(4);
            if (state.glbViewer) state.glbViewer.setWeaponFloat(state.floatVal);
          }
          if (it.weapon_id !== state.activeWeaponId) {
            $("select-weapon").value = String(it.weapon_id);
            await selectWeapon(it.weapon_id);
          }
          if (it.skin_id) {
            const matched = state.skins.find((s) => s.id === it.skin_id);
            if (matched) await selectSkin(matched);
          }
          toast(`Loaded ${it.weapon} | ${it.skin} ${wearTag}`);
        }
      };
      grid.appendChild(card);
    }
  };

  async function loadCurrentInventory() {
    const res = await api("/api/inventory/current");
    if (res && res.ok) {
      state.inventoryItems = res.items || [];
      state.inventoryLabel = res.label || "my_inventory";
      renderInventoryGrid();
    }
  }

  if ($("inv-filter")) {
    $("inv-filter").oninput = renderInventoryGrid;
  }
  if ($("btn-inv-fetch")) {
    $("btn-inv-fetch").onclick = async () => {
      const q = ($("inv-query")?.value || "").trim();
      if (!q) return toast("Enter a SteamID64, profile URL, or vanity name");
      $("inv-summary").textContent = `FETCHING PUBLIC CS2 INVENTORY FOR ${q}...`;
      const res = await api("/api/inventory/fetch", { query: q });
      if (res && res.ok) {
        state.inventoryItems = res.items || [];
        state.inventoryLabel = res.label || q;
        renderInventoryGrid();
        if (state.invLocked) await syncInvLockUi();
        addLog("INVENTORY", `Indexed Steam ${state.inventoryLabel} (${state.inventoryItems.length} unique entries) -> ${res.csv_path}`);
        toast(`Indexed & exported CSV (${state.inventoryItems.length} entries)`);
      } else {
        $("inv-summary").textContent = `ERROR: ${res?.error || "Failed to fetch Steam inventory"}`;
        toast(res?.error || "Steam fetch failed");
      }
    };
  }
  if ($("btn-inv-default")) {
    $("btn-inv-default").onclick = async () => {
      const res = await api("/api/inventory/import_default", {});
      if (res && res.ok) {
        state.inventoryItems = res.items || [];
        state.inventoryLabel = res.label || "my_inventory";
        renderInventoryGrid();
        if (state.invLocked) await syncInvLockUi();
        addLog("INVENTORY", `Loaded My Inventory -> ${res.csv_path}`);
        toast(`Loaded My Inventory (${state.inventoryItems.length} entries)`);
      }
    };
  }
  if ($("btn-inv-import") && $("inv-file-input")) {
    $("btn-inv-import").onclick = () => $("inv-file-input").click();
    $("inv-file-input").onchange = (e) => {
      const file = e.target.files && e.target.files[0];
      if (!file) return;
      const reader = new FileReader();
      reader.onload = async () => {
        const res = await api("/api/inventory/import_file", {
          filename: file.name,
          content: String(reader.result || ""),
        });
        if (res && res.ok) {
          state.inventoryItems = res.items || [];
          state.inventoryLabel = res.label || file.name;
          renderInventoryGrid();
          if (state.invLocked) await syncInvLockUi();
          addLog("INVENTORY", `Imported ${file.name} (${state.inventoryItems.length} entries) -> ${res.csv_path}`);
          toast(`Imported ${file.name} (${state.inventoryItems.length} entries)`);
        } else {
          toast("Import failed");
        }
      };
      reader.readAsText(file);
      e.target.value = "";
    };
  }
  if ($("btn-inv-all-on")) {
    $("btn-inv-all-on").onclick = async () => {
      const r = await api("/api/inventory/toggle", { all: true });
      if (r && r.ok && r.items) state.inventoryItems = r.items;
      renderInventoryGrid();
      if (state.invLocked) await syncInvLockUi();
    };
  }
  if ($("btn-inv-all-off")) {
    $("btn-inv-all-off").onclick = async () => {
      const r = await api("/api/inventory/toggle", { all: false });
      if (r && r.ok && r.items) state.inventoryItems = r.items;
      renderInventoryGrid();
      if (state.invLocked) await syncInvLockUi();
    };
  }
  if ($("btn-inv-csv")) {
    $("btn-inv-csv").onclick = async () => {
      const res = await api("/api/inventory/export_csv", {});
      if (res && res.ok) {
        addLog("EXPORT", `Saved inventory CSV to ${res.csv_path}`);
        toast(`Saved CSV: ${res.csv_path}`);
      } else {
        toast(res?.error || "CSV export failed");
      }
    };
  }

  // Left-click drag = orbit, Right/Middle-click drag = pan, scroll = zoom (up to 6.5x), dblclick = reset
  const apply2dTransform = () => {
    const img = $("preview-2d");
    if (img) {
      img.style.transform = `translate(${state.pan2dX}px, ${state.pan2dY}px) scale(${state.zoom2d})`;
    }
  };
  const attachOrbit = (el) => {
    el.addEventListener("contextmenu", (e) => e.preventDefault());
    el.addEventListener("mousedown", (e) => {
      if (e.button === 2 || e.button === 1) {
        e.preventDefault();
        state.dragMode = "pan";
        state.dragging = true;
      } else if (e.button === 0) {
        state.dragMode = "orbit";
        state.dragging = true;
      } else {
        return;
      }
      state.lastX = e.clientX;
      state.lastY = e.clientY;
    });
    el.addEventListener("dblclick", () => {
      state.zoom = 1.05;
      if (state.hasGlb && state.glbViewer) {
        state.glbViewer.yaw = 1.57;
        state.glbViewer.pitch = 0.08;
        state.glbViewer.zoom = 1.05;
        state.glbViewer.panX = 0;
        state.glbViewer.panY = 0;
        state.glbViewer.render();
      }
    });
    el.addEventListener("wheel", (e) => {
      e.preventDefault();
      const factor = e.deltaY < 0 ? 1.16 : 0.86;
      state.zoom = Math.max(0.45, Math.min(6.5, state.zoom * factor));
      if (state.hasGlb && state.glbViewer) {
        state.glbViewer.zoom = state.zoom;
        state.glbViewer.render();
      } else {
        draw3D();
      }
    }, { passive: false });
  };
  attachOrbit($("canvas-3d"));
  attachOrbit($("canvas-glb"));

  // 2D weapon preview zoom (scroll up to 5x) & pan (left/right drag, double-click reset)
  const p2d = $("preview-2d");
  p2d.addEventListener("contextmenu", (e) => e.preventDefault());
  p2d.addEventListener("mousedown", (e) => {
    if (e.button !== 0 && e.button !== 2 && e.button !== 1) return;
    state.dragging2d = true;
    state.lastX = e.clientX;
    state.lastY = e.clientY;
  });
  p2d.addEventListener("wheel", (e) => {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.18 : 0.85;
    state.zoom2d = Math.max(1.0, Math.min(5.0, state.zoom2d * factor));
    if (state.zoom2d <= 1.02) {
      state.pan2dX = 0;
      state.pan2dY = 0;
    }
    apply2dTransform();
  }, { passive: false });
  p2d.addEventListener("dblclick", () => {
    state.zoom2d = 1.0;
    state.pan2dX = 0;
    state.pan2dY = 0;
    apply2dTransform();
  });

  window.addEventListener("mousemove", (e) => {
    const dx = e.clientX - state.lastX;
    const dy = e.clientY - state.lastY;
    if (state.dragging2d) {
      state.lastX = e.clientX;
      state.lastY = e.clientY;
      state.pan2dX += dx;
      state.pan2dY += dy;
      apply2dTransform();
      return;
    }
    if (!state.dragging) return;
    state.lastX = e.clientX;
    state.lastY = e.clientY;
    if (state.hasGlb && state.glbViewer) {
      if (e.shiftKey || state.dragMode === "pan") {
        const panScale = (state.glbViewer.radius * 0.0028) / Math.max(0.4, state.glbViewer.zoom);
        state.glbViewer.panX -= dx * panScale;
        state.glbViewer.panY += dy * panScale;
      } else {
        state.glbViewer.yaw -= dx * 0.009;
        state.glbViewer.pitch = Math.max(-1.25, Math.min(1.25, state.glbViewer.pitch + dy * 0.007));
      }
      state.glbViewer.render();
    } else {
      state.yaw += dx * 0.008;
      state.pitch = Math.max(-0.7, Math.min(0.7, state.pitch + dy * 0.006));
      draw3D();
    }
  });
  window.addEventListener("mouseup", () => {
    state.dragging = false;
    state.dragging2d = false;
  });

  // Custom frameless window titlebar controls
  const dragArea = $("win-drag-area");
  if (dragArea) {
    dragArea.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      if (e.target.closest("button, input, select, .status-pill")) return;
      api("/api/window/drag", {});
    });
    dragArea.addEventListener("dblclick", (e) => {
      if (e.target.closest("button, input, select, .status-pill")) return;
      api("/api/window/maximize", {});
    });
  }
  if ($("btn-win-min")) $("btn-win-min").onclick = () => api("/api/window/minimize", {});
  if ($("btn-win-max")) $("btn-win-max").onclick = () => api("/api/window/maximize", {});
  if ($("btn-win-close")) $("btn-win-close").onclick = () => api("/api/window/close", {});

  // Rain & wet-surface FX toggle
  const fxRainBtn = $("btn-fx-rain");
  if (fxRainBtn) {
    fxRainBtn.onclick = () => {
      if (!state.glbViewer) return;
      const next = !state.glbViewer.rainEnabled;
      state.glbViewer.setRainEnabled(next);
      fxRainBtn.textContent = next ? "FX: RAIN" : "FX: CLEAR";
      fxRainBtn.classList.toggle("fx-active", next);
    };
  }

  const hudCam = $("hud-mapcam");
  if (hudCam) {
    hudCam.onclick = () => {
      if (hudCam.dataset.copy) {
        navigator.clipboard.writeText(hudCam.dataset.copy);
        toast("Copied map camera coords!");
      }
    };
  }
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      $("library-modal").classList.add("hidden");
      return;
    }
    const tag = (document.activeElement && document.activeElement.tagName) || "";
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
    if (!state.glbViewer || !state.glbViewer.envProfile || !state.glbViewer.envProfile.cam) return;
    const gv = state.glbViewer;
    const k = e.key.toLowerCase();
    const mc = gv.envProfile.cam;
    const yawRad = ((mc.yaw + (gv.mapYawOffset || 0)) * Math.PI) / 180;
    const step = e.ctrlKey ? 2.5 : 0.75;
    if (!gv.mapPosOffset) gv.mapPosOffset = [0, 0, 0];
    if (k === "w") {
      gv.mapPosOffset[0] += Math.cos(yawRad) * step;
      gv.mapPosOffset[2] += Math.sin(yawRad) * step;
      gv.render();
    } else if (k === "s") {
      gv.mapPosOffset[0] -= Math.cos(yawRad) * step;
      gv.mapPosOffset[2] -= Math.sin(yawRad) * step;
      gv.render();
    } else if (k === "a") {
      gv.mapPosOffset[0] += Math.sin(yawRad) * step;
      gv.mapPosOffset[2] -= Math.cos(yawRad) * step;
      gv.render();
    } else if (k === "d") {
      gv.mapPosOffset[0] -= Math.sin(yawRad) * step;
      gv.mapPosOffset[2] += Math.cos(yawRad) * step;
      gv.render();
    } else if (k === "e") {
      gv.mapPosOffset[1] += step;
      gv.render();
    } else if (k === "q") {
      gv.mapPosOffset[1] -= step;
      gv.render();
    } else if (k === "r") {
      gv.mapPosOffset = [0, 0, 0];
      gv.mapYawOffset = 0;
      gv.mapPitchOffset = 0;
      gv.render();
      toast("Reset map camera");
    }
  });
  // Prevent native WebKitGTK/Wayland image drag-and-drop freezes
  window.addEventListener("dragstart", (e) => e.preventDefault());
  window.addEventListener("drop", (e) => e.preventDefault());
  window.addEventListener("dragover", (e) => e.preventDefault());
  window.addEventListener("resize", syncCanvasSizes);
  if (window.ResizeObserver) {
    const stage = document.querySelector(".viewport-stage");
    if (stage) new ResizeObserver(syncCanvasSizes).observe(stage);
  }
}

async function bootstrap() {
  initEmptySlots();
  bindEvents();
  renderSlots();
  draw3D();

  const init = await api("/api/init");
  state.profiles = init.profiles || {};
  setMode("COLOR_MATCH");

  $("lib-count").textContent = init.library_count || 0;
  $("api-status").textContent = `CATALOG: ${init.skin_count || 0} SKINS / ${init.sticker_count || 0} STICKERS`;
  $("api-status").classList.add("ok");

  const vlmOk = init.vlm_status?.ok;
  $("vlm-status").textContent = vlmOk
    ? `VLM: ${init.vlm_status.backend?.toUpperCase() || "VULKAN"} READY`
    : "VLM: STANDBY";
  $("vlm-status").classList.add(vlmOk ? "ok" : "warn");

  state.weapons = init.weapons || [];
  const invRes = await api("/api/inventory/current");
  if (invRes && invRes.ok) {
    state.inventoryItems = invRes.items || [];
    state.inventoryLabel = invRes.label || "my_inventory";
  }
  populateWeaponDropdown();
  const wsel = $("select-weapon");

  const defaultW = state.weapons.find((w) => w.weapon_id === 7) || state.weapons[0];
  if (defaultW) {
    wsel.value = defaultW.weapon_id;
    await selectWeapon(defaultW.weapon_id);
  }

  addLog("SYSTEM", "CS2 Panorama Workbench online. Choose SHOWCASE or WACKY mode and enter a craft prompt.");
  if (init.cs2_vpk) addLog("VPK", `Auto-detected CS2 VPK: ${init.cs2_vpk}`);
  else addLog("VPK", "CS2 VPK not detected — parametric studio 3D fallback active.");
}

bootstrap();
