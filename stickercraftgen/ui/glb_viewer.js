// Pure WebGL binary glTF 2.0 (.glb) viewer for extracted CS2 weapon models
// Zero external dependencies; renders with 3-point studio lighting + orbit/zoom.

class GlbViewer {
  constructor(canvas) {
    this.canvas = canvas;
    // Prefer WebGL 2 (OpenGL ES 3.0), fall back to WebGL 1
    this.gl =
      canvas.getContext("webgl2", { antialias: true, preserveDrawingBuffer: true }) ||
      canvas.getContext("webgl", { antialias: true, preserveDrawingBuffer: true });
    this.isWebGL2 = typeof WebGL2RenderingContext !== "undefined" && this.gl instanceof WebGL2RenderingContext;
    this.maxTexUnits = this.gl ? (this.gl.getParameter(this.gl.MAX_TEXTURE_IMAGE_UNITS) || 8) : 8;
    this.meshes = [];
    this.textures = new Map();
    this.albedoCache = new Map();
    this.overrideTex = null;
    this.requestedAlbedoUrl = null;
    this.center = [0, 0, 0];
    this.radius = 1;
    this.bbox = { min: [-1, -1, -1], max: [1, 1, 1] };
    this.lastVp = null;
    this.onRender = null;
    this.yaw = 1.57; // CS2 natural side profile inspect angle
    this.pitch = 0.08;
    this.zoom = 1.05;
    this.panX = 0.0;
    this.panY = 0.0;
    this.loadedUrl = null;
    this.skinTint = [1.0, 1.0, 1.0];
    this.skinMix = 0.0;
    this.useLegacyModel = false;
    this.hasLegacyMesh = false;
    this.hasHdMesh = false;
    this.stickerSlots = [];
    this.stickerTexCache = new Map();
    this.backdropTexCache = new Map();
    this.backdropTex = null;
    this.backdropName = "studio";
    this.dioramaMeshes = [];
    this.dioramaTextures = new Map();
    this.dioramaLoadedMap = null;
    this.dioramaCenter = [0, 0, 0];
    this.dioramaRadius = 10;
    this.weaponId = 7;
    this.rainEnabled = false;
    this.rainStart = performance.now();
    this._rainRaf = null;
    this.mapYawOffset = 0;
    this.mapPitchOffset = 0;
    this.mapPosOffset = [0, 0, 0];
    this.onMapCamChange = null;
    this.weaponFloat = 0.01;
    this.envProfile = {
      sky: [0.42, 0.48, 0.58],
      ground: [0.10, 0.09, 0.08],
      keyColor: [1.0, 0.97, 0.92],
      keyDir: [0.55, 0.78, 0.62],
      fillColor: [0.75, 0.86, 1.0],
      rimColor: [1.0, 0.88, 0.70],
      cam: null,
    };
    if (this.gl) {
      this._initShaders();
      this._initStickerShader();
      this._initSkyShader();
      this._initDioramaShader();
      this._initBlurPass();
      this._initRainPass();
      this.gl.enable(this.gl.DEPTH_TEST);
    }
  }

  _initRainPass() {
    const gl = this.gl;
    if (!gl) return;
    const vsSrc = `
      attribute vec2 aPos;
      varying vec2 vUv;
      void main() {
        vUv = aPos * 0.5 + 0.5;
        gl_Position = vec4(aPos, 0.0, 1.0);
      }
    `;
    const fsSrc = `
      precision mediump float;
      varying vec2 vUv;
      uniform float uTime;
      uniform float uAspect;
      float hash21(vec2 p) {
        p = fract(p * vec2(123.34, 456.21));
        p += dot(p, p + 45.32);
        return fract(p.x * p.y);
      }
      float rainLayer(vec2 uv, float scale, float speed, float slant) {
        vec2 p = vec2(uv.x * uAspect + uv.y * slant, uv.y) * scale;
        p.y += uTime * speed;
        vec2 id = floor(p);
        vec2 gv = fract(p) - 0.5;
        float n = hash21(id);
        if (n < 0.72) return 0.0;
        float xOff = (fract(n * 31.7) - 0.5) * 0.6;
        float dX = abs(gv.x - xOff);
        float streak = smoothstep(0.032, 0.0, dX) * smoothstep(0.5, 0.1, abs(gv.y));
        return streak * (0.35 + 0.65 * fract(n * 17.3));
      }
      void main() {
        float r = 0.0;
        r += rainLayer(vUv, 26.0, 4.8, 0.16) * 0.45;
        r += rainLayer(vUv + vec2(0.37, 0.19), 42.0, 6.4, 0.18) * 0.30;
        r += rainLayer(vUv + vec2(0.71, 0.53), 64.0, 8.2, 0.14) * 0.20;
        gl_FragColor = vec4(0.78, 0.86, 0.96, clamp(r * 0.48, 0.0, 0.45));
      }
    `;
    const compile = (type, src) => {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      return sh;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    this.rainProg = prog;
    this.rainLoc = {
      aPos: gl.getAttribLocation(prog, "aPos"),
      uTime: gl.getUniformLocation(prog, "uTime"),
      uAspect: gl.getUniformLocation(prog, "uAspect"),
    };
  }

  setRainEnabled(enabled) {
    this.rainEnabled = Boolean(enabled);
    if (this._rainRaf) {
      cancelAnimationFrame(this._rainRaf);
      this._rainRaf = null;
    }
    if (this.rainEnabled) {
      const tick = () => {
        if (!this.rainEnabled) return;
        this._renderSkipResize();
        this._rainRaf = requestAnimationFrame(tick);
      };
      this._rainRaf = requestAnimationFrame(tick);
    } else {
      this.render();
    }
  }

  _initBlurPass() {
    const gl = this.gl;
    if (!gl) return;
    const vsSrc = `
      attribute vec2 aPos;
      varying vec2 vUv;
      void main() {
        vUv = aPos * 0.5 + 0.5;
        gl_Position = vec4(aPos, 0.0, 1.0);
      }
    `;
    const fsSrc = `
      precision mediump float;
      varying vec2 vUv;
      uniform sampler2D uTex;
      uniform vec2 uTexel;
      void main() {
        // Smooth Gaussian disk blur (zero crosshatch stepping!)
        vec3 sum = texture2D(uTex, vUv).rgb * 0.14;
        sum += texture2D(uTex, vUv + uTexel * vec2( 1.2,  0.0)).rgb * 0.08;
        sum += texture2D(uTex, vUv + uTexel * vec2(-1.2,  0.0)).rgb * 0.08;
        sum += texture2D(uTex, vUv + uTexel * vec2( 0.0,  1.2)).rgb * 0.08;
        sum += texture2D(uTex, vUv + uTexel * vec2( 0.0, -1.2)).rgb * 0.08;
        sum += texture2D(uTex, vUv + uTexel * vec2( 1.5,  1.5)).rgb * 0.06;
        sum += texture2D(uTex, vUv + uTexel * vec2(-1.5,  1.5)).rgb * 0.06;
        sum += texture2D(uTex, vUv + uTexel * vec2( 1.5, -1.5)).rgb * 0.06;
        sum += texture2D(uTex, vUv + uTexel * vec2(-1.5, -1.5)).rgb * 0.06;
        sum += texture2D(uTex, vUv + uTexel * vec2( 2.8,  1.0)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2(-2.8,  1.0)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2( 2.8, -1.0)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2(-2.8, -1.0)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2( 1.0,  2.8)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2(-1.0,  2.8)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2( 1.0, -2.8)).rgb * 0.0375;
        sum += texture2D(uTex, vUv + uTexel * vec2(-1.0, -2.8)).rgb * 0.0375;
        float vig = 1.0 - smoothstep(0.45, 1.05, length(vUv - 0.5) * 1.45);
        gl_FragColor = vec4(sum * (0.76 + 0.22 * vig), 1.0);
      }
    `;
    const compile = (type, src) => {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      return sh;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    this.blurProg = prog;
    this.blurLoc = {
      aPos: gl.getAttribLocation(prog, "aPos"),
      uTex: gl.getUniformLocation(prog, "uTex"),
      uTexel: gl.getUniformLocation(prog, "uTexel"),
    };
    this.bgFbo = null;
    this.bgTex = null;
    this.bgRbo = null;
    this.bgW = 0;
    this.bgH = 0;
  }

  _ensureBgFbo(w, h) {
    const gl = this.gl;
    const bw = Math.max(128, Math.round(w * 0.5));
    const bh = Math.max(128, Math.round(h * 0.5));
    if (this.bgFbo && this.bgW === bw && this.bgH === bh) return;
    if (this.bgFbo) gl.deleteFramebuffer(this.bgFbo);
    if (this.bgTex) gl.deleteTexture(this.bgTex);
    if (this.bgRbo) gl.deleteRenderbuffer(this.bgRbo);

    this.bgTex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.bgTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, bw, bh, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    this.bgRbo = gl.createRenderbuffer();
    gl.bindRenderbuffer(gl.RENDERBUFFER, this.bgRbo);
    gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT16, bw, bh);

    this.bgFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.bgFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, this.bgTex, 0);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, this.bgRbo);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    this.bgW = bw;
    this.bgH = bh;
  }

  _initDioramaShader() {
    const gl = this.gl;
    const vsSrc = `
      attribute vec3 aPos;
      attribute vec2 aUv;
      uniform mat4 uMvp;
      varying vec2 vUv;
      void main() {
        vUv = aUv;
        gl_Position = uMvp * vec4(aPos, 1.0);
      }
    `;
    const fsSrc = `
      precision mediump float;
      varying vec2 vUv;
      uniform sampler2D uTex;
      uniform float uHasTex;
      uniform vec3 uTint;
      void main() {
        if (uHasTex < 0.5) discard;
        vec4 tex = texture2D(uTex, vUv);
        if (tex.a < 0.35) discard;
        gl_FragColor = vec4(tex.rgb * uTint * 0.76, 1.0);
      }
    `;
    const compile = (type, src) => {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      return sh;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    this.dioProg = prog;
    this.dioLoc = {
      aPos: gl.getAttribLocation(prog, "aPos"),
      aUv: gl.getAttribLocation(prog, "aUv"),
      uMvp: gl.getUniformLocation(prog, "uMvp"),
      uTex: gl.getUniformLocation(prog, "uTex"),
      uHasTex: gl.getUniformLocation(prog, "uHasTex"),
      uTint: gl.getUniformLocation(prog, "uTint"),
    };
  }

  async loadDioramaMap(mapName) {
    const gl = this.gl;
    if (!gl || !mapName || mapName === "studio") {
      this._clearDiorama();
      return;
    }
    if (this.dioramaLoadedMap === mapName && this.dioramaMeshes.length > 0) return;
    this._clearDiorama();
    const url = `/api/map_asset/${encodeURIComponent(mapName)}/world.glb`;
    let res;
    try {
      res = await fetch(url);
    } catch (_) {
      return;
    }
    if (!res.ok) return;
    const buf = await res.arrayBuffer();
    const dv = new DataView(buf);
    if (dv.getUint32(0, true) !== 0x46546c67) return;
    let offset = 12, json = null, bin = null;
    while (offset < buf.byteLength) {
      const cl = dv.getUint32(offset, true);
      const ct = dv.getUint32(offset + 4, true);
      const data = buf.slice(offset + 8, offset + 8 + cl);
      if (ct === 0x4e4f534a) json = JSON.parse(new TextDecoder().decode(data));
      else if (ct === 0x004e4942) bin = data;
      offset += 8 + cl;
    }
    if (!json || !bin) return;

    const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
    const loadDioTex = (imgIdx) => {
      if (imgIdx == null) return null;
      if (this.dioramaTextures.has(imgIdx)) return this.dioramaTextures.get(imgIdx);
      const imgDef = json.images && json.images[imgIdx];
      if (!imgDef || !imgDef.uri) return null;
      const lower = imgDef.uri.toLowerCase();
      if (lower.includes("_normal") || lower.includes("_ao_") || lower.includes("_rough") || lower.includes("_metalness")) {
        return null;
      }
      const tex = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([120, 108, 92, 255]));
      const img = new Image();
      img.onload = () => {
        const c = document.createElement("canvas");
        c.width = 256; c.height = 256;
        c.getContext("2d").drawImage(img, 0, 0, 256, 256);
        gl.bindTexture(gl.TEXTURE_2D, tex);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, c);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
        this.render();
      };
      img.src = `/api/map_asset/${encodeURIComponent(mapName)}/${encodeURIComponent(imgDef.uri)}`;
      this.dioramaTextures.set(imgIdx, tex);
      return tex;
    };

    const visit = (idx, parentMat) => {
      const node = json.nodes[idx];
      const local = node.matrix ? new Float32Array(node.matrix) : mat4FromTRS(node.translation, node.rotation, node.scale);
      const world = mat4Mul(parentMat, local);
      if (node.mesh != null) {
        const mesh = json.meshes[node.mesh];
        const mLow = (mesh.name || "").toLowerCase();
        // Skip transparent smoke/fog/decal overlay cards so they never draw as solid blocking walls
        if (
          mLow.includes("smoke_backdrop") ||
          mLow.includes("steam_backdrop") ||
          mLow.includes("fog_card") ||
          mLow.includes("mesh_overlay") ||
          mLow.includes("dust_backdrop") ||
          mLow.includes("lightshaft") ||
          mLow.includes("steam_001_additive")
        ) {
          return;
        }
        for (const prim of mesh.primitives || []) {
          if (prim.attributes.POSITION == null) continue;
          const matLow = (prim.material != null && json.materials && json.materials[prim.material] && json.materials[prim.material].name || "").toLowerCase();
          if (
            matLow.includes("smoke_backdrop") ||
            matLow.includes("steam_backdrop") ||
            matLow.includes("fog_card") ||
            matLow.includes("mesh_overlay") ||
            matLow.includes("dust_backdrop") ||
            matLow.includes("lightshaft") ||
            matLow.includes("steam_001_additive")
          ) {
            continue;
          }
          const pos = this._readAccessor(json, bin, prim.attributes.POSITION);
          if (!pos) continue;
          for (let i = 0; i < pos.count; i += Math.max(1, Math.floor(pos.count / 16))) {
            const x = pos.data[i * 3], y = pos.data[i * 3 + 1], z = pos.data[i * 3 + 2];
            const wx = world[0] * x + world[4] * y + world[8] * z + world[12];
            const wy = world[1] * x + world[5] * y + world[9] * z + world[13];
            const wz = world[2] * x + world[6] * y + world[10] * z + world[14];
            if (wx < min[0]) min[0] = wx; if (wx > max[0]) max[0] = wx;
            if (wy < min[1]) min[1] = wy; if (wy > max[1]) max[1] = wy;
            if (wz < min[2]) min[2] = wz; if (wz > max[2]) max[2] = wz;
          }
          const posBuf = gl.createBuffer();
          gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
          gl.bufferData(gl.ARRAY_BUFFER, pos.data, gl.STATIC_DRAW);
          let uvBuf = null;
          if (prim.attributes.TEXCOORD_0 != null) {
            const uv = this._readAccessor(json, bin, prim.attributes.TEXCOORD_0);
            if (uv) {
              uvBuf = gl.createBuffer();
              gl.bindBuffer(gl.ARRAY_BUFFER, uvBuf);
              gl.bufferData(gl.ARRAY_BUFFER, uv.data, gl.STATIC_DRAW);
            }
          }
          let uv1Buf = null;
          if (prim.attributes.TEXCOORD_1 != null) {
            const uv1 = this._readAccessor(json, bin, prim.attributes.TEXCOORD_1);
            if (uv1) {
              uv1Buf = gl.createBuffer();
              gl.bindBuffer(gl.ARRAY_BUFFER, uv1Buf);
              gl.bufferData(gl.ARRAY_BUFFER, uv1.data, gl.STATIC_DRAW);
            }
          }
          let idxBuf = null, idxCount = 0, idxType = gl.UNSIGNED_SHORT;
          if (prim.indices != null) {
            const ia = this._readAccessor(json, bin, prim.indices);
            if (ia) {
              idxBuf = gl.createBuffer();
              gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf);
              gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, ia.data, gl.STATIC_DRAW);
              idxCount = ia.count;
              idxType = ia.type === 5125 ? gl.UNSIGNED_INT : ia.type === 5121 ? gl.UNSIGNED_BYTE : gl.UNSIGNED_SHORT;
            }
          }
          let tex = null;
          if (prim.material != null && json.materials && json.materials[prim.material]) {
            const pbr = json.materials[prim.material].pbrMetallicRoughness || {};
            if (pbr.baseColorTexture && json.textures) {
              const td = json.textures[pbr.baseColorTexture.index];
              if (td && td.source != null) tex = loadDioTex(td.source);
            }
          }
          this.dioramaMeshes.push({ world, posBuf, uvBuf, idxBuf, idxCount, idxType, vertCount: pos.count, tex });
        }
      }
      for (const ch of node.children || []) visit(ch, world);
    };
    const sceneIdx = json.scene || 0;
    const roots = (json.scenes && json.scenes[sceneIdx] && json.scenes[sceneIdx].nodes) || [];
    for (const r of roots) visit(r, mat4Identity());
    if (isFinite(min[0])) {
      this.dioramaCenter = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, (min[2] + max[2]) * 0.5];
      this.dioramaRadius = Math.max(1, Math.hypot(max[0] - min[0], max[1] - min[1], max[2] - min[2]) * 0.5);
    }
    this.dioramaLoadedMap = mapName;
    this.render();
  }

  _clearDiorama() {
    const gl = this.gl;
    if (!gl) return;
    for (const m of this.dioramaMeshes) {
      if (m.posBuf) gl.deleteBuffer(m.posBuf);
      if (m.uvBuf) gl.deleteBuffer(m.uvBuf);
      if (m.idxBuf) gl.deleteBuffer(m.idxBuf);
    }
    for (const t of this.dioramaTextures.values()) gl.deleteTexture(t);
    this.dioramaMeshes = [];
    this.dioramaTextures.clear();
    this.dioramaLoadedMap = null;
  }

  _initSkyShader() {
    const gl = this.gl;
    const vsSrc = `
      attribute vec2 aPos;
      varying vec2 vNdc;
      void main() {
        vNdc = aPos;
        gl_Position = vec4(aPos, 0.9999, 1.0);
      }
    `;
    const fsSrc = `
      #ifdef GL_FRAGMENT_PRECISION_HIGH
      precision highp float;
      #else
      precision mediump float;
      #endif
      varying vec2 vNdc;
      uniform sampler2D uSkyTex;
      uniform float uYaw;
      uniform float uPitch;
      uniform float uAspect;
      void main() {
        vec3 dir = normalize(vec3(vNdc.x * uAspect * 0.62, vNdc.y * 0.62, -1.0));
        // Rotate sky direction by camera pitch & yaw so orbiting rotates the CS2 skybox naturally
        float cp = cos(-uPitch), sp = sin(-uPitch);
        dir = vec3(dir.x, dir.y * cp - dir.z * sp, dir.y * sp + dir.z * cp);
        float cy = cos(-uYaw), sy = sin(-uYaw);
        dir = vec3(dir.x * cy + dir.z * sy, dir.y, -dir.x * sy + dir.z * cy);
        float u = atan(dir.z, dir.x) / (2.0 * 3.14159265) + 0.5;
        float v = 0.5 - asin(clamp(dir.y, -1.0, 1.0)) / 3.14159265;
        vec3 col = texture2D(uSkyTex, vec2(u, v)).rgb;
        // Subtle vignette so the weapon silhouette pops cleanly in front of the skybox
        float vig = 1.0 - smoothstep(0.55, 1.45, length(vNdc));
        gl_FragColor = vec4(col * (0.68 + 0.28 * vig), 1.0);
      }
    `;
    const compile = (type, src) => {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
        console.error("Sky GLSL error:", gl.getShaderInfoLog(sh));
      }
      return sh;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    this.skyProg = prog;
    this.skyLoc = {
      aPos: gl.getAttribLocation(prog, "aPos"),
      uSkyTex: gl.getUniformLocation(prog, "uSkyTex"),
      uYaw: gl.getUniformLocation(prog, "uYaw"),
      uPitch: gl.getUniformLocation(prog, "uPitch"),
      uAspect: gl.getUniformLocation(prog, "uAspect"),
    };
    this.skyBuf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.skyBuf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  }

  setWeaponId(weaponId) {
    this.weaponId = weaponId || 7;
    this.render();
  }

  setWeaponFloat(floatVal) {
    this.weaponFloat = Math.max(0.0, Math.min(1.0, Number(floatVal) || 0.0));
    this.render();
  }

  _weaponRailParams(min, max) {
    const lenX = max[0] - min[0];
    const lenY = max[1] - min[1];
    const lenZ = max[2] - min[2];
    const longIsZ = lenZ >= lenX;
    const totalLong = longIsZ ? lenZ : lenX;
    const midLong = longIsZ ? (min[2] + max[2]) * 0.5 : (min[0] + max[0]) * 0.5;
    const midThick = longIsZ ? (min[0] + max[0]) * 0.5 : (min[2] + max[2]) * 0.5;
    const wid = this.weaponId;
    // Per-weapon CS2 receiver / slide placement zones
    if (wid === 61) {
      // USP-S: shifted back onto slide so stickers avoid the suppressor
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.16,
        spanLong: totalLong * 0.16,
        centerY: min[1] + lenY * 0.83,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.008, Math.min(lenY * 0.095, totalLong * 0.028)),
      };
    }
    if ([1, 2, 3, 4, 30, 32, 36, 63, 64].includes(wid)) {
      // Pistols: flat upper slide
      return {
        longIsZ,
        centerLong: midLong + totalLong * 0.04,
        spanLong: totalLong * 0.34,
        centerY: min[1] + lenY * 0.83,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.008, Math.min(lenY * 0.095, totalLong * 0.055)),
      };
    }
    if ([9, 11, 38, 40].includes(wid)) {
      // Snipers (AWP, SSG 08, G3SG1, SCAR-20): main receiver & scope rail area
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.02,
        spanLong: totalLong * 0.18,
        centerY: min[1] + lenY * 0.66,
        spanY: lenY * 0.06,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.10, totalLong * 0.028)),
      };
    }
    if (wid === 60) {
      // M4A1-S: shifted back onto receiver so stickers avoid the long suppressor
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.10,
        spanLong: totalLong * 0.17,
        centerY: min[1] + lenY * 0.66,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.09, totalLong * 0.028)),
      };
    }
    if (wid === 10) {
      // FAMAS: flat upper-mid receiver strip above trigger guard & magazine, below carry handle
      return {
        longIsZ,
        centerLong: midLong + totalLong * 0.01,
        spanLong: totalLong * 0.17,
        centerY: min[1] + lenY * 0.68,
        spanY: lenY * 0.04,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.078, totalLong * 0.030)),
      };
    }
    if ([8, 39].includes(wid)) {
      // AUG / SG 553: flat lower/mid receiver below rail
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.03,
        spanLong: totalLong * 0.19,
        centerY: min[1] + lenY * 0.62,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.088, totalLong * 0.033)),
      };
    }
    if (wid === 19) {
      // P90: bullpup SMG body below top sight rail
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.02,
        spanLong: totalLong * 0.24,
        centerY: min[1] + lenY * 0.56,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.09, totalLong * 0.034)),
      };
    }
    if ([17, 33, 34].includes(wid)) {
      // Compact SMGs (MAC-10, MP7, MP9): square/tall profile with magazine
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.02,
        spanLong: totalLong * 0.26,
        centerY: min[1] + lenY * 0.75,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.085, totalLong * 0.034)),
      };
    }
    if ([23, 24, 26].includes(wid)) {
      // Mid-length SMGs (MP5-SD, UMP-45, PP-Bizon)
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.06,
        spanLong: totalLong * 0.20,
        centerY: min[1] + lenY * 0.72,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.09, totalLong * 0.032)),
      };
    }
    if ([25, 27, 29, 35, 14, 28].includes(wid)) {
      // Shotguns & Machineguns (XM1014, MAG-7, Sawed-Off, Nova, M249, Negev)
      return {
        longIsZ,
        centerLong: midLong - totalLong * 0.05,
        spanLong: totalLong * 0.20,
        centerY: min[1] + lenY * 0.72,
        spanY: lenY * 0.05,
        centerThick: midThick,
        baseHalfSize: Math.max(0.01, Math.min(lenY * 0.09, totalLong * 0.031)),
      };
    }
    // Standard Rifles (AK-47, M4A4, Galil AR)
    return {
      longIsZ,
      centerLong: midLong - totalLong * 0.04,
      spanLong: totalLong * 0.22,
      centerY: min[1] + lenY * 0.76,
      spanY: lenY * 0.06,
      centerThick: midThick,
      baseHalfSize: Math.max(0.01, Math.min(lenY * 0.095, totalLong * 0.035)),
    };
  }

  setBackdrop(name) {
    const profiles = {
      studio: { sky: [0.42, 0.48, 0.58], ground: [0.10, 0.09, 0.08], keyColor: [1.0, 0.97, 0.92], keyDir: [0.55, 0.78, 0.62], fillColor: [0.75, 0.86, 1.0], rimColor: [1.0, 0.88, 0.70], cam: null },
      dust2: { sky: [0.58, 0.72, 0.92], ground: [0.34, 0.28, 0.21], keyColor: [1.04, 1.00, 0.93], keyDir: [0.62, 0.72, 0.48], fillColor: [0.70, 0.86, 1.06], rimColor: [1.05, 0.96, 0.82], cam: { pos: [39.93, 1.08, 33.40], pitch: 2.20, yaw: 19.75, fov: 35.0 } },
      mirage: { sky: [0.56, 0.72, 0.96], ground: [0.38, 0.29, 0.20], keyColor: [1.10, 1.00, 0.88], keyDir: [0.52, 0.80, 0.44], fillColor: [0.70, 0.86, 1.10], rimColor: [1.08, 0.95, 0.78], cam: { pos: [-41.5, -2.0, -7.5], pitch: 2.0, yaw: 202.0, fov: 35.0 } },
      nuke: { sky: [0.64, 0.74, 0.86], ground: [0.22, 0.26, 0.31], keyColor: [0.98, 1.02, 1.10], keyDir: [0.38, 0.86, 0.44], fillColor: [0.78, 0.90, 1.04], rimColor: [0.88, 0.95, 1.08], cam: { pos: [16.26, -10.80, 23.50], pitch: 1.0, yaw: 270.0, fov: 35.0 } },
      vertigo: { sky: [0.68, 0.78, 0.95], ground: [0.28, 0.30, 0.35], keyColor: [1.08, 1.10, 1.14], keyDir: [0.48, 0.80, 0.52], fillColor: [0.78, 0.92, 1.12], rimColor: [0.98, 1.02, 1.10], cam: { pos: [-20.30, 300.80, -21.20], pitch: 2.0, yaw: 87.10, fov: 35.0 } },
      italy_sunset: { sky: [0.50, 0.46, 0.74], ground: [0.30, 0.19, 0.14], keyColor: [1.36, 0.74, 0.42], keyDir: [0.82, 0.28, 0.52], fillColor: [0.54, 0.62, 0.98], rimColor: [1.32, 0.66, 0.34], cam: { pos: [-13.50, -2.50, -22.00], pitch: -1.0, yaw: 206.0, fov: 35.0 } },
    };
    this.backdropName = name in profiles ? name : "studio";
    this.envProfile = profiles[this.backdropName];

    if (this.backdropName === "studio") {
      this.backdropTex = null;
      this._clearDiorama();
      this.render();
      return;
    }
    this.mapYawOffset = 0;
    this.mapPitchOffset = 0;
    this.mapPosOffset = [0, 0, 0];
    this.loadDioramaMap(this.backdropName);
    const url = `/api/backdrop_png?name=${encodeURIComponent(this.backdropName)}`;
    if (this.backdropTexCache.has(url)) {
      this.backdropTex = this.backdropTexCache.get(url);
      this.render();
      return;
    }
    const gl = this.gl;
    const img = new Image();
    img.onload = () => {
      const tex = gl.createTexture();
      if (this._uploadSafeTexture(tex, img)) {
        gl.bindTexture(gl.TEXTURE_2D, tex);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        this.backdropTexCache.set(url, tex);
        if (this.backdropName === name) {
          this.backdropTex = tex;
          this.render();
        }
      } else {
        gl.deleteTexture(tex);
      }
    };
    img.src = url;
    this.render();
  }

  _initStickerShader() {
    const gl = this.gl;
    const vsSrc = `
      attribute vec3 aPos;
      attribute vec2 aUv;
      uniform mat4 uMvp;
      varying vec2 vUv;
      void main() {
        vUv = aUv;
        gl_Position = uMvp * vec4(aPos, 1.0);
      }
    `;
    const fsSrc = `
      precision mediump float;
      varying vec2 vUv;
      uniform sampler2D uTex;
      uniform float uWear;
      void main() {
        vec4 c = texture2D(uTex, vUv);
        if (c.a < 0.08) discard;
        // Subtle wear fade matching CS2 scrape
        float alpha = c.a * max(0.38, 1.0 - uWear * 0.35);
        gl_FragColor = vec4(c.rgb, alpha);
      }
    `;
    const compile = (type, src) => {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
        console.error("GLSL compile error:", gl.getShaderInfoLog(sh));
      }
      return sh;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    this.stickerProg = prog;
    this.stickerLoc = {
      aPos: gl.getAttribLocation(prog, "aPos"),
      aUv: gl.getAttribLocation(prog, "aUv"),
      uMvp: gl.getUniformLocation(prog, "uMvp"),
      uTex: gl.getUniformLocation(prog, "uTex"),
      uWear: gl.getUniformLocation(prog, "uWear"),
    };
    this.stickerQuadPos = gl.createBuffer();
    this.stickerQuadUv = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.stickerQuadUv);
    // Right-side-up & un-mirrored UVs for WebGL camera facing the AK-47's side profile
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([1, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 1]),
      gl.STATIC_DRAW
    );
  }

  _loadScratchesTexture() {
    const gl = this.gl;
    if (!gl || this.scratchesTex) return;
    // Default neutral 1x1 fallback until VPK scratches PNG loads
    const fallback = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, fallback);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([128, 128, 128, 255]));
    this.scratchesTex = fallback;

    const img = new Image();
    img.onload = () => {
      if (!img.naturalWidth || !img.naturalHeight) return;
      const tex = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.generateMipmap(gl.TEXTURE_2D);
      this.scratchesTex = tex;
      gl.deleteTexture(fallback);
      this.render();
    };
    img.src = "/api/sticker_scratches_png";
  }

  _uploadRawWearTexture(tex, img) {
    const gl = this.gl;
    if (!img.naturalWidth || !img.naturalHeight) return null;
    // Measure actual non-zero alpha range [minA, maxA] on a fast 96x96 sample
    let minA = 1.0;
    let maxA = 0.0;
    try {
      const c = document.createElement("canvas");
      c.width = 96;
      c.height = 96;
      const ctx = c.getContext("2d");
      ctx.drawImage(img, 0, 0, 96, 96);
      const data = ctx.getImageData(0, 0, 96, 96).data;
      for (let i = 3; i < data.length; i += 4) {
        const a = data[i];
        if (a > 6) {
          const nf = a / 255.0;
          if (nf < minA) minA = nf;
          if (nf > maxA) maxA = nf;
        }
      }
    } catch (_) {}
    if (maxA <= minA) {
      minA = 0.05;
      maxA = 0.92;
    }

    gl.bindTexture(gl.TEXTURE_2D, tex);
    // CRITICAL: disable premultiplied alpha so Valve's wear-mask alpha channel (1..254)
    // is uploaded untouched without darkening/corrupting RGB pixels!
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    return { tex, minA, maxA };
  }

  _detectStickerFinish(name) {
    const n = (name || "").toLowerCase();
    if (n.includes("(holo)")) return 1.0;
    if (n.includes("(foil)")) return 2.0;
    if (n.includes("(gold)")) return 3.0;
    if (n.includes("(glitter)")) return 4.0;
    if (n.includes("(lenticular)")) return 5.0;
    return 0.0;
  }

  setStickers(slots) {
    this.stickerSlots = Array.isArray(slots) ? slots.filter((s) => s && s.def_index > 0) : [];
    const gl = this.gl;
    if (!gl) return;
    for (const s of this.stickerSlots) {
      const url = `/api/sticker_vpk_png?def_index=${encodeURIComponent(s.def_index)}`;
      if (this.stickerTexCache.has(url)) continue;
      this.stickerTexCache.set(url, null); // mark loading
      const img = new Image();
      img.onload = () => {
        const tex = gl.createTexture();
        const entry = this._uploadRawWearTexture(tex, img);
        if (entry) {
          this.stickerTexCache.set(url, entry);
          this.render();
        } else {
          gl.deleteTexture(tex);
        }
      };
      img.src = url;
    }
    this.render();
  }

  setLegacyModel(useLegacy) {
    this.useLegacyModel = Boolean(useLegacy);
    this.render();
  }

  _uploadSafeTexture(tex, img) {
    const gl = this.gl;
    const nw = img.naturalWidth || img.width || 0;
    const nh = img.naturalHeight || img.height || 0;
    if (nw === 0 || nh === 0) return false;
    // Downscale to safe power-of-two (<= 1024) so WebGL1 never creates an incomplete black texture
    const potSize = (n) => {
      if (this.isWebGL2) return Math.min(2048, n);
      if (n >= 1024) return 1024;
      if (n >= 512) return 512;
      if (n >= 256) return 256;
      return 128;
    };
    const tw = potSize(nw);
    const th = potSize(nh);
    const c = document.createElement("canvas");
    c.width = tw;
    c.height = th;
    const ctx = c.getContext("2d");
    ctx.drawImage(img, 0, 0, tw, th);

    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, c);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.generateMipmap(gl.TEXTURE_2D);
    return true;
  }

  resize() {
    const rect = this.canvas.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.round(rect.width * dpr);
    const h = Math.round(rect.height * dpr);
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
  }

  setPaintkitInfo(info) {
    const gl = this.gl;
    if (!gl || !info) {
      this.paintStyle = 0;
      this.patternTex = null;
      this.setAlbedoUrl(null);
      return;
    }
    this.paintStyle = info.style || 0;
    this.paintColors = [
      info.color0 || [0.5, 0.5, 0.5],
      info.color1 || [0.5, 0.5, 0.5],
      info.color2 || [0.5, 0.5, 0.5],
      info.color3 || [0.5, 0.5, 0.5],
    ];
    this.patternTransform = [
      info.tex_scale || 1.0,
      ((info.tex_rot_deg || 0.0) * Math.PI) / 180.0,
      (info.tex_offset && info.tex_offset[0]) || 0.0,
      (info.tex_offset && info.tex_offset[1]) || 0.0,
    ];
    if (info.style === 0 && info.albedo_url) {
      this.patternTex = null;
      this.setAlbedoUrl(info.albedo_url);
    } else if (info.style >= 2 && info.pattern_url) {
      this.overrideTex = null;
      this.skinMix = 0.0;
      const url = info.pattern_url;
      this.requestedPatternUrl = url;
      if (this.albedoCache.has(url)) {
        this.patternTex = this.albedoCache.get(url);
        this.render();
      } else {
        this.patternTex = null;
        this.render();
        const img = new Image();
        img.onload = () => {
          const tex = gl.createTexture();
          if (this._uploadSafeTexture(tex, img)) {
            this.albedoCache.set(url, tex);
            if (this.requestedPatternUrl === url) {
              this.patternTex = tex;
              this.render();
            }
          } else {
            gl.deleteTexture(tex);
          }
        };
        img.src = url;
      }
    } else {
      // Solid / anodized style == 1 (color0) or fallback
      this.overrideTex = null;
      this.patternTex = null;
      this.skinMix = 0.0;
      this.render();
    }
  }

  setSkinFinish(rgb, mix = 0.45) {
    if (rgb && rgb.length === 3) {
      this.skinTint = [
        Math.max(0.18, rgb[0] / 255),
        Math.max(0.18, rgb[1] / 255),
        Math.max(0.18, rgb[2] / 255),
      ];
      this.skinMix = mix;
    } else {
      this.skinTint = [1.0, 1.0, 1.0];
      this.skinMix = 0.0;
    }
    this.render();
  }

  setAlbedoUrl(url) {
    const gl = this.gl;
    this.requestedAlbedoUrl = url || null;
    if (!gl || !url) {
      this.overrideTex = null;
      this.render();
      return;
    }
    // Instant cache hit: swap GPU texture handle in 0 ms!
    if (this.albedoCache.has(url)) {
      this.overrideTex = this.albedoCache.get(url);
      this.skinMix = 0.0;
      this.render();
      return;
    }
    // Clear previous skin texture while loading so a 404 never leaves a stale skin stuck
    this.overrideTex = null;
    this.render();
    const img = new Image();
    img.onload = () => {
      const tex = gl.createTexture();
      if (this._uploadSafeTexture(tex, img)) {
        this.albedoCache.set(url, tex);
        if (this.requestedAlbedoUrl === url) {
          this.overrideTex = tex;
          this.skinMix = 0.0;
          this.render();
        }
      } else {
        gl.deleteTexture(tex);
      }
    };
    img.onerror = () => {
      if (this.requestedAlbedoUrl === url) {
        this.overrideTex = null;
        this.render();
      }
    };
    img.src = url;
  }

  _initShaders() {
    const gl = this.gl;
    const vsSrc = `
      attribute vec3 aPos;
      attribute vec3 aNorm;
      attribute vec4 aTangent;
      attribute vec2 aUv;
      attribute vec2 aUv1;
      uniform mat4 uMvp;
      uniform mat4 uModel;
      varying vec3 vNorm;
      varying vec3 vTang;
      varying float vTanSign;
      varying vec3 vWorldPos;
      varying vec2 vUv;
      varying vec2 vUv1;
      void main() {
        vec4 wp = uModel * vec4(aPos, 1.0);
        vWorldPos = wp.xyz;
        vNorm = normalize(mat3(uModel) * aNorm);
        vTang = mat3(uModel) * aTangent.xyz;
        vTanSign = aTangent.w;
        vUv = aUv;
        vUv1 = aUv1;
        gl_Position = uMvp * vec4(aPos, 1.0);
      }
    `;
    const fsSrc = `
      #ifdef GL_FRAGMENT_PRECISION_HIGH
      precision highp float;
      #else
      precision mediump float;
      #endif
      varying vec3 vNorm;
      varying vec3 vTang;
      varying float vTanSign;
      varying vec3 vWorldPos;
      varying vec2 vUv;
      varying vec2 vUv1;
      uniform sampler2D uTex;
      uniform float uHasTex;
      uniform sampler2D uNormTex;
      uniform float uHasNormTex;
      uniform sampler2D uRoughTex;
      uniform float uHasRoughTex;
      uniform sampler2D uAoTex;
      uniform float uHasAoTex;
      uniform vec3 uBaseColor;
      uniform vec3 uCamPos;
      uniform vec3 uSkinTint;
      uniform float uSkinMix;

      // Real 3D surface-projected sticker decals (wraps onto the actual mesh triangles — ZERO floating quads!)
      uniform sampler2D uStTex0;
      uniform sampler2D uStTex1;
      uniform sampler2D uStTex2;
      uniform sampler2D uStTex3;
      uniform sampler2D uStTex4;
      uniform sampler2D uScratchesTex;
      uniform vec4 uStParams[5]; // x=along, y=height, z=halfSize, w=rotationRad
      uniform vec2 uStState[5];  // x=enabled(0/1), y=wear(0..1)
      uniform float uStFinish[5]; // 0=paper, 1=holo, 2=foil, 3=gold, 4=glitter, 5=lenticular
      uniform vec2 uStAlphaRange[5]; // x=minA, y=maxA per sticker
      uniform vec3 uDecalOrigin; // centerLong, centerY, longIsZ(1 or 0)
      uniform vec3 uDecalSpan;   // spanLong, spanY, centerThick
      uniform vec3 uSkyColor;
      uniform vec3 uGroundColor;
      uniform vec3 uKeyColor;
      uniform vec3 uKeyDir;
      uniform vec3 uFillColor;
      uniform vec3 uRimColor;
      uniform float uWeaponFloat;
      uniform float uRain;
      uniform float uTime;
      uniform sampler2D uPatternTex;
      uniform float uPaintStyle; // 0=uv_albedo, 1=solid, 2..5=TEXCOORD_1 pattern + color0..3
      uniform float uHasPatternTex;
      uniform vec3 uColor0;
      uniform vec3 uColor1;
      uniform vec3 uColor2;
      uniform vec3 uColor3;
      uniform vec4 uPatternTransform; // x=scale, y=rotRad, z=offX, w=offY

      vec4 sampleSticker(int idx, vec2 uv) {
        if (idx == 0) return texture2D(uStTex0, uv);
        if (idx == 1) return texture2D(uStTex1, uv);
        if (idx == 2) return texture2D(uStTex2, uv);
        if (idx == 3) return texture2D(uStTex3, uv);
        return texture2D(uStTex4, uv);
      }

      struct DecalResult {
        vec3 albedo;
        float stickerMask;
        float finishType;
      };

      // Sin-free, overflow-safe hash12 (works reliably across all GPUs)
      float scrapeHash(vec2 p) {
        vec3 p3 = fract(vec3(p.xyx) * 0.1031);
        p3 += dot(p3, p3.yzx + 33.33);
        return fract((p3.x + p3.y) * p3.z);
      }

      float valueNoise(vec2 p) {
        vec2 i = floor(p);
        vec2 f = fract(p);
        f = f * f * (3.0 - 2.0 * f);
        float a = scrapeHash(i);
        float b = scrapeHash(i + vec2(1.0, 0.0));
        float c = scrapeHash(i + vec2(0.0, 1.0));
        float d = scrapeHash(i + vec2(1.0, 1.0));
        return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
      }

      float fbmScrape(vec2 uv) {
        float v = 0.0;
        v += valueNoise(uv * 6.0) * 0.50;
        v += valueNoise(uv * 15.0) * 0.30;
        v += valueNoise(uv * 34.0) * 0.20;
        return v;
      }

      vec3 holoSpectrum(float t) {
        vec3 a = vec3(0.50, 0.50, 0.50);
        vec3 b = vec3(0.50, 0.50, 0.50);
        vec3 c = vec3(1.00, 1.00, 1.00);
        vec3 d = vec3(0.00, 0.33, 0.67);
        return a + b * cos(6.28318 * (c * t + d));
      }

      DecalResult applySurfaceStickers(vec3 baseAlbedo, vec3 n, vec3 wp, vec3 viewDir) {
        DecalResult res;
        res.albedo = baseAlbedo;
        res.stickerMask = 0.0;
        res.finishType = 0.0;
        bool longIsZ = uDecalOrigin.z > 0.5;
        float sideDot = longIsZ ? n.x : n.z;
        if (sideDot < 0.32) return res;
        float sideMask = smoothstep(0.32, 0.58, sideDot);

        float along = longIsZ ? wp.z : wp.x;
        float wy = wp.y;
        float thickCoord = longIsZ ? wp.x : wp.z;
        if (thickCoord < uDecalSpan.z - 0.008) return res;

        for (int i = 0; i < 5; i++) {
          if (uStState[i].x < 0.5) continue;
          vec4 p = uStParams[i];
          float du = along - (uDecalOrigin.x + p.x * uDecalSpan.x);
          float dv = wy - (uDecalOrigin.y - p.y * uDecalSpan.y);
          float hs = p.z;
          float cs = cos(-p.w);
          float sn = sin(-p.w);
          float ru = du * cs - dv * sn;
          float rv = du * sn + dv * cs;
          vec2 suv = vec2(0.5 - ru / (2.0 * hs), 0.5 - rv / (2.0 * hs));
          if (suv.x >= 0.0 && suv.x <= 1.0 && suv.y >= 0.0 && suv.y <= 1.0) {
            vec4 st = sampleSticker(i, suv);
            float wear = clamp(uStState[i].y, 0.0, 1.0);
            // Spot-on CS2 VPK wear-mask scraping + VPK sticker_default_scratches_psd + backing rim
            if (wear >= 0.995 || st.a <= 0.024) continue;
            vec2 ar = uStAlphaRange[i];
            float spanA = max(0.02, ar.y - ar.x);
            float normMask = clamp((st.a - ar.x) / spanA, 0.0, 1.0);
            float scratch = texture2D(uScratchesTex, suv * 1.65 + vec2(float(i) * 0.23, 0.17)).r;
            float hasMultiStage = smoothstep(0.06, 0.22, ar.y - ar.x);
            float wearScore = mix(
              scratch * 0.85 + normMask * 0.15,
              normMask * 0.74 + scratch * 0.26,
              hasMultiStage
            );
            float threshold = wear * 1.03;
            if (wearScore <= threshold) continue;

            float a = smoothstep(threshold, threshold + 0.03, wearScore) * sideMask;
            float backingRim = smoothstep(threshold, threshold + 0.015, wearScore)
              * (1.0 - smoothstep(threshold + 0.02, threshold + 0.075, wearScore))
              * smoothstep(0.04, 0.20, wear);

            vec3 stLin = pow(max(st.rgb, vec3(0.0)), vec3(2.2)) * 1.38;
            float fin = uStFinish[i];
            if (fin > 0.5 && fin < 1.5 || fin > 4.5) {
              // Holo / Lenticular iridescent view-dependent spectrum
              float ndv = dot(n, viewDir);
              vec3 irid = holoSpectrum(ndv * 2.4 + suv.x * 1.7 + suv.y * 1.1);
              float lumaSt = dot(stLin, vec3(0.299, 0.587, 0.114));
              stLin = mix(stLin, stLin * (0.65 + 1.15 * irid), clamp(0.35 + lumaSt * 0.55, 0.0, 0.85));
            } else if (fin > 2.5 && fin < 3.5) {
              // Gold metallic luster boost
              stLin *= vec3(1.18, 1.02, 0.62);
            } else if (fin > 3.5 && fin < 4.5) {
              // Glitter sparkling micro-facets
              float cell = scrapeHash(floor(suv * 115.0));
              if (cell > 0.78) {
                float glint = pow(max(dot(n, normalize(uKeyDir + viewDir)), 0.0), 3.0);
                vec3 spark = holoSpectrum(cell * 11.3 + dot(n, viewDir));
                stLin += spark * (0.35 + 1.45 * glint);
              }
            }
            // Subtle off-white paper/adhesive edge along scrape boundary
            stLin = mix(stLin, vec3(0.55, 0.53, 0.49), backingRim * 0.62);

            res.albedo = mix(res.albedo, stLin, a);
            res.stickerMask = max(res.stickerMask, a);
            res.finishType = mix(res.finishType, fin, smoothstep(0.15, 0.45, a));
          }
        }
        return res;
      }

      void main() {
        vec3 n = normalize(vNorm);
        if (uHasNormTex > 0.5 && dot(vTang, vTang) > 0.0001) {
          vec3 tRaw = vTang - n * dot(n, vTang);
          if (dot(tRaw, tRaw) > 0.0001) {
            vec3 t = normalize(tRaw);
            vec3 b = cross(n, t) * (vTanSign < 0.0 ? -1.0 : 1.0);
            vec3 tn = texture2D(uNormTex, vUv).xyz * 2.0 - 1.0;
            vec3 nPert = t * tn.x + b * tn.y + n * tn.z;
            if (dot(nPert, nPert) > 0.0001) n = normalize(nPert);
          }
        }
        vec3 v = normalize(uCamPos - vWorldPos);
        vec3 r = reflect(-v, n);

        // Convert base weapon albedo from sRGB -> linear space for physically accurate lighting
        vec3 albedoSrgb = uHasTex > 0.5 ? texture2D(uTex, vUv).rgb : uBaseColor;
        float lumaSrgb = dot(albedoSrgb, vec3(0.299, 0.587, 0.114));
        vec3 tintedSrgb = mix(albedoSrgb, uSkinTint * (0.45 + 0.95 * lumaSrgb), uSkinMix);
        // Real CS2 TEXCOORD_1 pattern/color-mask compositing (Fade, Carbon Fiber, Candy Apple, DDPAT, etc.)
        if (uPaintStyle > 0.5 && uPaintStyle < 1.5) {
          float meshDetail = 0.72 + 0.42 * lumaSrgb;
          tintedSrgb = clamp(uColor0 * meshDetail, 0.0, 1.0);
        } else if (uPaintStyle >= 1.5 && uHasPatternTex > 0.5) {
          float cs = cos(uPatternTransform.y);
          float sn = sin(uPatternTransform.y);
          vec2 uvScaled = vUv1 * uPatternTransform.x;
          vec2 pUv = vec2(uvScaled.x * cs - uvScaled.y * sn, uvScaled.x * sn + uvScaled.y * cs) + uPatternTransform.zw;
          vec3 pat = texture2D(uPatternTex, pUv).rgb;
          vec3 col = uColor0;
          if (pat.r > 0.95 && pat.b > 0.95 && pat.g < 0.05) {
            // Flat magenta edge-wear dummy mask: preserve Base Coat (uColor0) with subtle dark-channel contrast
            col = mix(uColor0, uColor3, 0.25 * (1.0 - lumaSrgb));
          } else {
            col = mix(col, uColor1, pat.r);
            col = mix(col, uColor2, pat.g);
            col = mix(col, uColor3, pat.b);
          }
          float meshDetail = 0.72 + 0.42 * lumaSrgb;
          tintedSrgb = clamp(col * meshDetail, 0.0, 1.0);
        }
        // Real 3D weapon float wear simulation (0.00 FN -> 1.00 BS reveals brushed steel scratches)
        if (uWeaponFloat > 0.02) {
          float wNoise = fbmScrape(vUv * 5.0 + vec2(3.1, 7.7));
          float edgeMask = pow(1.0 - abs(dot(n, v)), 1.5);
          float wearAmount = clamp((uWeaponFloat * 1.15 - (1.0 - wNoise) * 0.72 + edgeMask * 0.25) * 1.6, 0.0, 1.0);
          vec3 bareMetal = vec3(0.26, 0.27, 0.29);
          tintedSrgb = mix(tintedSrgb, bareMetal, wearAmount * smoothstep(0.02, 0.85, uWeaponFloat) * 0.75);
        }
        vec3 baseLinear = pow(max(tintedSrgb, vec3(0.0)), vec3(2.2));
        float sat = max(max(tintedSrgb.r, tintedSrgb.g), tintedSrgb.b) - min(min(tintedSrgb.r, tintedSrgb.g), tintedSrgb.b);
        // Deepen neutral dark gunmetal/polymer toe on albedo-texture skins without crushing pattern-colored skins
        float baseLuma = dot(baseLinear, vec3(0.299, 0.587, 0.114));
        float darkToe = (uPaintStyle < 0.5 ? 1.0 : 0.0)
          * (1.0 - smoothstep(0.10, 0.36, baseLuma))
          * (1.0 - smoothstep(0.08, 0.26, sat));
        baseLinear *= mix(1.0, 0.22, darkToe);

        // Estimate weapon material metalness/roughness from glTF PBR map + chroma fallback BEFORE compositing stickers
        // Note: Source 2 rough maps pack roughness in .r (.g == 0), while standard glTF metallicRoughness packs roughness in .g, metalness in .b
        vec4 mrSample = uHasRoughTex > 0.5 ? texture2D(uRoughTex, vUv) : vec4(0.5, 0.5, 0.0, 1.0);
        float texRough = (mrSample.g > 0.01) ? clamp(mrSample.g, 0.12, 0.95) : clamp(mrSample.r, 0.12, 0.95);
        float texMetal = clamp(mrSample.b, 0.0, 0.95);
        float neutralMetal = clamp((1.0 - sat * 3.0) * smoothstep(0.48, 0.78, lumaSrgb) * 0.42, 0.04, 0.42);
        float gunMetal = uHasRoughTex > 0.5 ? max(texMetal, neutralMetal) : neutralMetal;
        float gunRough = uHasRoughTex > 0.5 ? texRough : mix(0.58, 0.32, gunMetal);
        float ao = uHasAoTex > 0.5 ? mix(1.0, texture2D(uAoTex, vUv).r, 0.85) : 1.0;

        DecalResult dec = applySurfaceStickers(baseLinear, n, vWorldPos, v);
        vec3 albedo = dec.albedo;
        float stMask = dec.stickerMask;
        float stFin = dec.finishType;

        // Per-finish sticker PBR properties (Paper vs Holo vs Foil vs Gold vs Glitter)
        float stMetal = (stFin > 1.5 && stFin < 3.5) ? 0.82 : (stFin > 0.5 && stFin < 1.5 ? 0.24 : 0.04);
        float stRough = (stFin > 1.5 && stFin < 3.5) ? 0.19 : (stFin > 0.5 && stFin < 1.5 ? 0.22 : 0.32);
        float metal = mix(gunMetal, stMetal, stMask);
        float rough = mix(gunRough, stRough, stMask);

        // Rain / wet surface clearcoat sheen + animated micro-droplet glints
        if (uRain > 0.5) {
          float wetMask = smoothstep(-0.1, 0.55, n.y);
          rough = mix(rough, rough * 0.52, 0.65 + 0.35 * wetMask);
          float drop = valueNoise(vWorldPos.xz * 24.0 + vec2(uTime * 0.4, uTime * 0.9));
          if (drop > 0.82 && wetMask > 0.2) {
            rough = min(rough, 0.12);
          }
        }

        // Calibrated linear-space CS2 map lighting rig (per-map skybox hemisphere + sun key + fill + rim)
        vec3 skyColor = uSkyColor;
        vec3 groundColor = uGroundColor * 0.55;
        vec3 hemiAmbient = mix(groundColor, skyColor, 0.5 + 0.5 * n.y);

        vec3 lKey = normalize(uKeyDir);
        vec3 lFill = normalize(vec3(-0.78, 0.40, -0.35));
        vec3 lRim = normalize(vec3(-0.15, 0.68, -0.82));

        float dKey = max(dot(n, lKey), 0.0);
        float dFill = max(dot(n, lFill), 0.0);
        float dRim = max(dot(n, lRim), 0.0);

        vec3 hKey = normalize(lKey + v);
        vec3 hFill = normalize(lFill + v);
        float ndotv = max(dot(n, v), 0.0);
        float fresnel = pow(1.0 - ndotv, 5.0);
        float shininess = mix(220.0, 18.0, rough * rough);

        vec3 F0 = mix(vec3(0.04), albedo, metal);
        vec3 kS = F0 + (vec3(1.0 - rough * 0.6) - F0) * fresnel;
        vec3 kD = (vec3(1.0) - kS) * (1.0 - metal);

        vec3 diffuse = kD * albedo * ao * (
          hemiAmbient * 0.24
          + dKey * uKeyColor * 1.40
          + dFill * uFillColor * 0.30
          + dRim * uRimColor * 0.28
        );
        float specKey = pow(max(dot(n, hKey), 0.0), shininess) * mix(0.20, 1.15, 1.0 - rough);
        float specFill = pow(max(dot(n, hFill), 0.0), shininess * 0.45) * 0.14;
        vec3 envRefl = mix(groundColor, skyColor, 0.5 + 0.5 * r.y) * mix(0.10, 0.48, metal) * (1.0 - rough * 0.45) * ao;
        vec3 rimSpec = uRimColor * pow(1.0 - ndotv, 4.0) * dRim * 0.26 * ao;
        vec3 specular = kS * (envRefl + rimSpec + uKeyColor * (specKey * dKey + specFill * dFill));

        // Linear ACES filmic tone map -> single sRGB encode
        vec3 color = (diffuse + specular) * 0.90;
        color = (color * (2.51 * color + 0.03)) / (color * (2.43 * color + 0.59) + 0.14);
        color = pow(clamp(color, 0.0, 1.0), vec3(1.0 / 2.2));
        gl_FragColor = vec4(color, 1.0);
      }
    `;
    const compile = (type, src) => {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
        console.error("GLSL compile error:", gl.getShaderInfoLog(sh));
      }
      return sh;
    };
    const prog = gl.createProgram();
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    this.prog = prog;
    this.loc = {
      aPos: gl.getAttribLocation(prog, "aPos"),
      aNorm: gl.getAttribLocation(prog, "aNorm"),
      aTangent: gl.getAttribLocation(prog, "aTangent"),
      aUv: gl.getAttribLocation(prog, "aUv"),
      aUv1: gl.getAttribLocation(prog, "aUv1"),
      uMvp: gl.getUniformLocation(prog, "uMvp"),
      uModel: gl.getUniformLocation(prog, "uModel"),
      uTex: gl.getUniformLocation(prog, "uTex"),
      uHasTex: gl.getUniformLocation(prog, "uHasTex"),
      uNormTex: gl.getUniformLocation(prog, "uNormTex"),
      uHasNormTex: gl.getUniformLocation(prog, "uHasNormTex"),
      uRoughTex: gl.getUniformLocation(prog, "uRoughTex"),
      uHasRoughTex: gl.getUniformLocation(prog, "uHasRoughTex"),
      uAoTex: gl.getUniformLocation(prog, "uAoTex"),
      uHasAoTex: gl.getUniformLocation(prog, "uHasAoTex"),
      uBaseColor: gl.getUniformLocation(prog, "uBaseColor"),
      uCamPos: gl.getUniformLocation(prog, "uCamPos"),
      uSkinTint: gl.getUniformLocation(prog, "uSkinTint"),
      uSkinMix: gl.getUniformLocation(prog, "uSkinMix"),
      uStTex: [0, 1, 2, 3, 4].map((i) => gl.getUniformLocation(prog, `uStTex${i}`)),
      uScratchesTex: gl.getUniformLocation(prog, "uScratchesTex"),
      uStParams: [0, 1, 2, 3, 4].map((i) => gl.getUniformLocation(prog, `uStParams[${i}]`)),
      uStState: [0, 1, 2, 3, 4].map((i) => gl.getUniformLocation(prog, `uStState[${i}]`)),
      uStFinish: [0, 1, 2, 3, 4].map((i) => gl.getUniformLocation(prog, `uStFinish[${i}]`)),
      uStAlphaRange: [0, 1, 2, 3, 4].map((i) => gl.getUniformLocation(prog, `uStAlphaRange[${i}]`)),
      uDecalOrigin: gl.getUniformLocation(prog, "uDecalOrigin"),
      uDecalSpan: gl.getUniformLocation(prog, "uDecalSpan"),
      uSkyColor: gl.getUniformLocation(prog, "uSkyColor"),
      uGroundColor: gl.getUniformLocation(prog, "uGroundColor"),
      uKeyColor: gl.getUniformLocation(prog, "uKeyColor"),
      uKeyDir: gl.getUniformLocation(prog, "uKeyDir"),
      uFillColor: gl.getUniformLocation(prog, "uFillColor"),
      uRimColor: gl.getUniformLocation(prog, "uRimColor"),
      uWeaponFloat: gl.getUniformLocation(prog, "uWeaponFloat"),
      uRain: gl.getUniformLocation(prog, "uRain"),
      uTime: gl.getUniformLocation(prog, "uTime"),
      uPatternTex: gl.getUniformLocation(prog, "uPatternTex"),
      uPaintStyle: gl.getUniformLocation(prog, "uPaintStyle"),
      uHasPatternTex: gl.getUniformLocation(prog, "uHasPatternTex"),
      uColor0: gl.getUniformLocation(prog, "uColor0"),
      uColor1: gl.getUniformLocation(prog, "uColor1"),
      uColor2: gl.getUniformLocation(prog, "uColor2"),
      uColor3: gl.getUniformLocation(prog, "uColor3"),
      uPatternTransform: gl.getUniformLocation(prog, "uPatternTransform"),
    };
    this.blankTex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.blankTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 0]));
    this._loadScratchesTexture();
  }

  async load(url) {
    if (!this.gl) return false;
    if (this.loadedUrl === url && this.meshes.length > 0) return true;
    this.overrideTex = null;
    this.requestedAlbedoUrl = null;
    const res = await fetch(url);
    if (!res.ok) return false;
    const buf = await res.arrayBuffer();
    const dv = new DataView(buf);
    if (dv.getUint32(0, true) !== 0x46546c67) return false; // "glTF"

    let offset = 12;
    let json = null;
    let bin = null;
    while (offset < buf.byteLength) {
      const chunkLen = dv.getUint32(offset, true);
      const chunkType = dv.getUint32(offset + 4, true);
      const chunkData = buf.slice(offset + 8, offset + 8 + chunkLen);
      if (chunkType === 0x4e4f534a) {
        json = JSON.parse(new TextDecoder().decode(chunkData));
      } else if (chunkType === 0x004e4942) {
        bin = chunkData;
      }
      offset += 8 + chunkLen;
    }
    if (!json || !bin) return false;

    this._clear();
    this._parseGltf(json, bin);
    this.loadedUrl = url;
    this.render();
    return this.meshes.length > 0;
  }

  _clear() {
    const gl = this.gl;
    for (const m of this.meshes) {
      if (m.posBuf) gl.deleteBuffer(m.posBuf);
      if (m.normBuf) gl.deleteBuffer(m.normBuf);
      if (m.uvBuf) gl.deleteBuffer(m.uvBuf);
      if (m.idxBuf) gl.deleteBuffer(m.idxBuf);
    }
    for (const tex of this.textures.values()) gl.deleteTexture(tex);
    for (const tex of this.albedoCache.values()) gl.deleteTexture(tex);
    this.albedoCache.clear();
    this.overrideTex = null;
    this.requestedAlbedoUrl = null;
    this.meshes = [];
    this.textures.clear();
  }

  _readAccessor(json, bin, idx) {
    const acc = json.accessors[idx];
    const bv = json.bufferViews[acc.bufferView];
    const compCounts = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT4: 16 };
    const nComp = compCounts[acc.type];
    const byteOffset = (bv.byteOffset || 0) + (acc.byteOffset || 0);
    const total = acc.count * nComp;

    if (acc.componentType === 5126) {
      return { data: new Float32Array(bin, byteOffset, total), type: acc.componentType, nComp, count: acc.count };
    }
    if (acc.componentType === 5123) {
      return { data: new Uint16Array(bin, byteOffset, total), type: acc.componentType, nComp, count: acc.count };
    }
    if (acc.componentType === 5125) {
      return { data: new Uint32Array(bin, byteOffset, total), type: acc.componentType, nComp, count: acc.count };
    }
    if (acc.componentType === 5121) {
      return { data: new Uint8Array(bin, byteOffset, total), type: acc.componentType, nComp, count: acc.count };
    }
    return null;
  }

  _parseGltf(json, bin) {
    const gl = this.gl;
    const min = [Infinity, Infinity, Infinity];
    const max = [-Infinity, -Infinity, -Infinity];

    // Load embedded OR external sibling PNG textures asynchronously
    const loadTex = (imgIdx) => {
      if (imgIdx == null) return null;
      if (this.textures.has(imgIdx)) return this.textures.get(imgIdx);
      const imgDef = json.images && json.images[imgIdx];
      if (!imgDef) return null;

      let imgSrc = null;
      let revokeAfter = false;
      if (imgDef.bufferView != null) {
        const bv = json.bufferViews[imgDef.bufferView];
        const slice = new Uint8Array(bin, bv.byteOffset || 0, bv.byteLength);
        const blob = new Blob([slice], { type: imgDef.mimeType || "image/png" });
        imgSrc = URL.createObjectURL(blob);
        revokeAfter = true;
      } else if (imgDef.uri) {
        imgSrc = `/assets/models/${imgDef.uri}`;
      } else {
        return null;
      }

      const tex = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([140, 148, 158, 255]));
      const img = new Image();
      img.onload = () => {
        this._uploadSafeTexture(tex, img);
        if (revokeAfter) URL.revokeObjectURL(imgSrc);
        this.render();
      };
      img.src = imgSrc;
      this.textures.set(imgIdx, tex);
      return tex;
    };

    const hasLegacy = (json.meshes || []).some((m) => m.name && m.name.toLowerCase().includes("legacy"));
    const hasHd = (json.meshes || []).some((m) => m.name && m.name.toLowerCase().includes("_hd"));
    this.hasLegacyMesh = hasLegacy;
    this.hasHdMesh = hasHd;

    const visitNode = (nodeIdx, parentMat) => {
      const node = json.nodes[nodeIdx];
      const local = node.matrix ? new Float32Array(node.matrix) : mat4FromTRS(node.translation, node.rotation, node.scale);
      const world = mat4Mul(parentMat, local);

      if (node.mesh != null) {
        const mesh = json.meshes[node.mesh];
        const mName = (mesh.name || "").toLowerCase();
        const isLegacy = mName.includes("legacy");
        const isHd = mName.includes("_hd");
        for (const prim of mesh.primitives || []) {
          if (prim.attributes.POSITION == null) continue;
          const pos = this._readAccessor(json, bin, prim.attributes.POSITION);
          if (!pos) continue;

          // Update bounding box using transformed vertices
          for (let i = 0; i < pos.count; i++) {
            const x = pos.data[i * 3], y = pos.data[i * 3 + 1], z = pos.data[i * 3 + 2];
            const wx = world[0] * x + world[4] * y + world[8] * z + world[12];
            const wy = world[1] * x + world[5] * y + world[9] * z + world[13];
            const wz = world[2] * x + world[6] * y + world[10] * z + world[14];
            if (wx < min[0]) min[0] = wx; if (wx > max[0]) max[0] = wx;
            if (wy < min[1]) min[1] = wy; if (wy > max[1]) max[1] = wy;
            if (wz < min[2]) min[2] = wz; if (wz > max[2]) max[2] = wz;
          }

          const posBuf = gl.createBuffer();
          gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
          gl.bufferData(gl.ARRAY_BUFFER, pos.data, gl.STATIC_DRAW);

          let normBuf = null;
          if (prim.attributes.NORMAL != null) {
            const norm = this._readAccessor(json, bin, prim.attributes.NORMAL);
            if (norm) {
              normBuf = gl.createBuffer();
              gl.bindBuffer(gl.ARRAY_BUFFER, normBuf);
              gl.bufferData(gl.ARRAY_BUFFER, norm.data, gl.STATIC_DRAW);
            }
          }

          let uvBuf = null;
          if (prim.attributes.TEXCOORD_0 != null) {
            const uv = this._readAccessor(json, bin, prim.attributes.TEXCOORD_0);
            if (uv) {
              uvBuf = gl.createBuffer();
              gl.bindBuffer(gl.ARRAY_BUFFER, uvBuf);
              gl.bufferData(gl.ARRAY_BUFFER, uv.data, gl.STATIC_DRAW);
            }
          }
          let uv1Buf = null;
          if (prim.attributes.TEXCOORD_1 != null) {
            const uv1 = this._readAccessor(json, bin, prim.attributes.TEXCOORD_1);
            if (uv1) {
              uv1Buf = gl.createBuffer();
              gl.bindBuffer(gl.ARRAY_BUFFER, uv1Buf);
              gl.bufferData(gl.ARRAY_BUFFER, uv1.data, gl.STATIC_DRAW);
            }
          }
          let tanBuf = null;
          if (prim.attributes.TANGENT != null) {
            const tan = this._readAccessor(json, bin, prim.attributes.TANGENT);
            if (tan) {
              tanBuf = gl.createBuffer();
              gl.bindBuffer(gl.ARRAY_BUFFER, tanBuf);
              gl.bufferData(gl.ARRAY_BUFFER, tan.data, gl.STATIC_DRAW);
            }
          }

          let idxBuf = null, idxCount = 0, idxType = gl.UNSIGNED_SHORT;
          if (prim.indices != null) {
            const idxAcc = this._readAccessor(json, bin, prim.indices);
            if (idxAcc) {
              idxBuf = gl.createBuffer();
              gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf);
              if (idxAcc.type === 5125) {
                // Native uint32 indices on WebGL 2; extension or uint16 fallback on WebGL 1
                if (this.isWebGL2 || gl.getExtension("OES_element_index_uint")) {
                  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idxAcc.data, gl.STATIC_DRAW);
                  idxType = gl.UNSIGNED_INT;
                } else {
                  const u16 = new Uint16Array(idxAcc.data.length);
                  for (let k = 0; k < idxAcc.data.length; k++) u16[k] = idxAcc.data[k];
                  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, u16, gl.STATIC_DRAW);
                  idxType = gl.UNSIGNED_SHORT;
                }
              } else {
                gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idxAcc.data, gl.STATIC_DRAW);
                idxType = idxAcc.type === 5121 ? gl.UNSIGNED_BYTE : gl.UNSIGNED_SHORT;
              }
              idxCount = idxAcc.count;
            }
          }

          let tex = null;
          let normTex = null;
          let roughTex = null;
          let aoTex = null;
          let baseColor = [0.58, 0.62, 0.67];
          if (prim.material != null && json.materials && json.materials[prim.material]) {
            const mat = json.materials[prim.material];
            const pbr = mat.pbrMetallicRoughness || {};
            if (pbr.baseColorFactor) baseColor = pbr.baseColorFactor.slice(0, 3);
            if (pbr.baseColorTexture && json.textures) {
              const tdef = json.textures[pbr.baseColorTexture.index];
              if (tdef && tdef.source != null) tex = loadTex(tdef.source);
            }
            if (mat.normalTexture && json.textures) {
              const ndef = json.textures[mat.normalTexture.index];
              if (ndef && ndef.source != null) normTex = loadTex(ndef.source);
            }
            if (pbr.metallicRoughnessTexture && json.textures) {
              const rdef = json.textures[pbr.metallicRoughnessTexture.index];
              if (rdef && rdef.source != null) roughTex = loadTex(rdef.source);
            }
            if (mat.occlusionTexture && json.textures) {
              const odef = json.textures[mat.occlusionTexture.index];
              if (odef && odef.source != null) aoTex = loadTex(odef.source);
            }
          }

          this.meshes.push({
            world,
            posBuf,
            normBuf,
            tanBuf,
            uvBuf,
            uv1Buf,
            idxBuf,
            idxCount,
            idxType,
            vertCount: pos.count,
            tex,
            normTex,
            roughTex,
            aoTex,
            baseColor,
            isLegacy,
            isHd,
          });
        }
      }

      for (const ch of node.children || []) visitNode(ch, world);
    };

    const sceneIdx = json.scene || 0;
    const roots = (json.scenes && json.scenes[sceneIdx] && json.scenes[sceneIdx].nodes) || [];
    for (const r of roots) visitNode(r, mat4Identity());

    if (isFinite(min[0])) {
      this.bbox = { min: min.slice(), max: max.slice() };
      this.center = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, (min[2] + max[2]) * 0.5];
      const dx = max[0] - min[0], dy = max[1] - min[1], dz = max[2] - min[2];
      this.radius = Math.max(0.01, Math.sqrt(dx * dx + dy * dy + dz * dz) * 0.5);
    }
  }

  projectPoint(wx, wy, wz) {
    if (!this.lastVp) return null;
    const m = this.lastVp;
    const cx = m[0] * wx + m[4] * wy + m[8] * wz + m[12];
    const cy = m[1] * wx + m[5] * wy + m[9] * wz + m[13];
    const cw = m[3] * wx + m[7] * wy + m[11] * wz + m[15];
    if (cw <= 1e-4) return null;
    const ndcX = cx / cw;
    const ndcY = cy / cw;
    return {
      x: (ndcX * 0.5 + 0.5) * this.canvas.width,
      y: (0.5 - ndcY * 0.5) * this.canvas.height,
      w: cw,
    };
  }

  // Render a crisp fixed side-profile 1920x1080 2D snapshot directly from the 3D WebGL 2 scene
  // so 2D Flat Weapon view ALWAYS matches 3D positions, wrapping, scraping, and lighting 1:1.
  captureFixed2D(outW = 1920, outH = 1080) {
    const gl = this.gl;
    if (!gl || this.meshes.length === 0) return null;
    const saved = {
      w: this.canvas.width,
      h: this.canvas.height,
      yaw: this.yaw,
      pitch: this.pitch,
      zoom: this.zoom,
      panX: this.panX,
      panY: this.panY,
    };
    this.canvas.width = outW;
    this.canvas.height = outH;
    this.yaw = 1.57;
    this.pitch = 0.0;
    this.zoom = 1.18;
    this.panX = 0.0;
    this.panY = 0.0;
    this._renderSkipResize();
    const dataUrl = this.canvas.toDataURL("image/png");
    this.canvas.width = saved.w;
    this.canvas.height = saved.h;
    this.yaw = saved.yaw;
    this.pitch = saved.pitch;
    this.zoom = saved.zoom;
    this.panX = saved.panX;
    this.panY = saved.panY;
    this._renderSkipResize();
    return dataUrl;
  }

  render() {
    const gl = this.gl;
    if (!gl || !this.prog || this.meshes.length === 0) return;
    this.resize();
    this._renderSkipResize();
  }

  _renderSkipResize() {
    const gl = this.gl;
    if (!gl || !this.prog || this.meshes.length === 0) return;
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(0.135, 0.155, 0.185, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    const aspect = this.canvas.width / Math.max(1, this.canvas.height);
    const hasBgScene = (this.backdropTex && this.skyProg) || (this.dioramaMeshes.length > 0 && this.dioProg && this.envProfile.cam);

    if (hasBgScene && this.blurProg) {
      // Render skybox + 3D CS2 diorama into half-res FBO, then composite with shallow depth-of-field bokeh blur!
      this._ensureBgFbo(this.canvas.width, this.canvas.height);
      gl.bindFramebuffer(gl.FRAMEBUFFER, this.bgFbo);
      gl.viewport(0, 0, this.bgW, this.bgH);
      gl.clearColor(0.135, 0.155, 0.185, 1.0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    }

    // Draw real CS2 Source 2 equirectangular skybox dome LOCKED at the map's [PR#]cam_default angle
    if (this.backdropTex && this.skyProg) {
      const mc = this.envProfile.cam;
      const skyYaw = mc ? (mc.yaw * Math.PI) / 180 : 1.31;
      const skyPitch = mc ? (-mc.pitch * Math.PI) / 180 : 0.0;
      gl.useProgram(this.skyProg);
      gl.depthMask(false);
      gl.disable(gl.DEPTH_TEST);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.backdropTex);
      gl.uniform1i(this.skyLoc.uSkyTex, 0);
      gl.uniform1f(this.skyLoc.uYaw, skyYaw);
      gl.uniform1f(this.skyLoc.uPitch, skyPitch);
      gl.uniform1f(this.skyLoc.uAspect, aspect);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.skyBuf);
      gl.enableVertexAttribArray(this.skyLoc.aPos);
      gl.vertexAttribPointer(this.skyLoc.aPos, 2, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.enable(gl.DEPTH_TEST);
      gl.depthMask(true);
    }

    // Draw real CS2 vanity diorama 3D map geometry LOCKED at Valve's exact [PR#]cam_default
    if (this.dioramaMeshes.length > 0 && this.dioProg && this.envProfile.cam) {
      gl.useProgram(this.dioProg);
      const mc = this.envProfile.cam;
      const lookYaw = ((mc.yaw + (this.mapYawOffset || 0)) * Math.PI) / 180;
      const lookPitch = ((mc.pitch + (this.mapPitchOffset || 0)) * Math.PI) / 180;
      const off = this.mapPosOffset || [0, 0, 0];
      const dEye = [mc.pos[0] + off[0], mc.pos[1] + off[1], mc.pos[2] + off[2]];
      if (typeof this.onMapCamChange === "function") {
        this.onMapCamChange({
          map: this.backdropName,
          pos: dEye,
          yaw: mc.yaw + (this.mapYawOffset || 0),
          pitch: mc.pitch + (this.mapPitchOffset || 0),
          fov: mc.fov || 35.0,
        });
      }
      const lookDist = 25.0;
      const dTarget = [
        dEye[0] + Math.cos(lookPitch) * Math.cos(lookYaw) * lookDist,
        dEye[1] - Math.sin(lookPitch) * lookDist,
        dEye[2] + Math.cos(lookPitch) * Math.sin(lookYaw) * lookDist,
      ];
      const dView = mat4LookAt(dEye, dTarget, [0, 1, 0]);
      const dProj = mat4Perspective(((mc.fov || 55.0) * Math.PI) / 180, aspect, 0.2, 220.0);
      const dVp = mat4Mul(dProj, dView);
      const ep = this.envProfile;
      gl.uniform3f(this.dioLoc.uTint, ep.keyColor[0], ep.keyColor[1], ep.keyColor[2]);

      gl.enable(gl.DEPTH_TEST);
      gl.depthMask(true);
      for (const m of this.dioramaMeshes) {
        gl.uniformMatrix4fv(this.dioLoc.uMvp, false, mat4Mul(dVp, m.world));
        gl.bindBuffer(gl.ARRAY_BUFFER, m.posBuf);
        gl.enableVertexAttribArray(this.dioLoc.aPos);
        gl.vertexAttribPointer(this.dioLoc.aPos, 3, gl.FLOAT, false, 0, 0);
        if (m.uvBuf && this.dioLoc.aUv >= 0) {
          gl.bindBuffer(gl.ARRAY_BUFFER, m.uvBuf);
          gl.enableVertexAttribArray(this.dioLoc.aUv);
          gl.vertexAttribPointer(this.dioLoc.aUv, 2, gl.FLOAT, false, 0, 0);
        } else if (this.dioLoc.aUv >= 0) {
          gl.disableVertexAttribArray(this.dioLoc.aUv);
        }
        if (m.tex) {
          gl.activeTexture(gl.TEXTURE0);
          gl.bindTexture(gl.TEXTURE_2D, m.tex);
          gl.uniform1i(this.dioLoc.uTex, 0);
          gl.uniform1f(this.dioLoc.uHasTex, 1.0);
        } else {
          gl.uniform1f(this.dioLoc.uHasTex, 0.0);
        }
        if (m.idxBuf) {
          gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, m.idxBuf);
          gl.drawElements(gl.TRIANGLES, m.idxCount, m.idxType, 0);
        } else {
          gl.drawArrays(gl.TRIANGLES, 0, m.vertCount);
        }
      }
    }

    if (hasBgScene && this.blurProg) {
      // Composite blurred background FBO onto main screen, then clear depth for crisp foreground gun
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, this.canvas.width, this.canvas.height);
      gl.disable(gl.DEPTH_TEST);
      gl.depthMask(false);
      gl.useProgram(this.blurProg);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.bgTex);
      gl.uniform1i(this.blurLoc.uTex, 0);
      gl.uniform2f(this.blurLoc.uTexel, 1.0 / this.bgW, 1.0 / this.bgH);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.skyBuf);
      gl.enableVertexAttribArray(this.blurLoc.aPos);
      gl.vertexAttribPointer(this.blurLoc.aPos, 2, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.enable(gl.DEPTH_TEST);
      gl.depthMask(true);
      gl.clear(gl.DEPTH_BUFFER_BIT);
    }

    const elapsedSec = (performance.now() - (this.rainStart || 0)) * 0.001;
    if (this.rainEnabled && this.rainProg) {
      gl.disable(gl.DEPTH_TEST);
      gl.depthMask(false);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
      gl.useProgram(this.rainProg);
      gl.uniform1f(this.rainLoc.uTime, elapsedSec);
      gl.uniform1f(this.rainLoc.uAspect, aspect);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.skyBuf);
      gl.enableVertexAttribArray(this.rainLoc.aPos);
      gl.vertexAttribPointer(this.rainLoc.aPos, 2, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.disable(gl.BLEND);
      gl.enable(gl.DEPTH_TEST);
      gl.depthMask(true);
    }

    gl.useProgram(this.prog);
    const ep = this.envProfile;
    gl.uniform3fv(this.loc.uSkyColor, ep.sky);
    gl.uniform3fv(this.loc.uGroundColor, ep.ground);
    gl.uniform3fv(this.loc.uKeyColor, ep.keyColor);
    gl.uniform3fv(this.loc.uKeyDir, ep.keyDir);
    gl.uniform3fv(this.loc.uFillColor, ep.fillColor);
    gl.uniform3fv(this.loc.uRimColor, ep.rimColor);
    gl.uniform1f(this.loc.uWeaponFloat, this.weaponFloat);
    gl.uniform1f(this.loc.uRain, this.rainEnabled ? 1.0 : 0.0);
    gl.uniform1f(this.loc.uTime, elapsedSec);
    const dist = (this.radius * 1.68) / Math.max(0.4, this.zoom);
    // Compute right/up vectors for smooth right-click camera panning
    const dirX = Math.cos(this.pitch) * Math.sin(this.yaw);
    const dirY = Math.sin(this.pitch);
    const dirZ = Math.cos(this.pitch) * Math.cos(this.yaw);
    const rgtX = Math.cos(this.yaw);
    const rgtZ = -Math.sin(this.yaw);
    const target = [
      this.center[0] + rgtX * this.panX,
      this.center[1] + this.panY,
      this.center[2] + rgtZ * this.panX,
    ];
    const camPos = [
      target[0] + dirX * dist,
      target[1] + dirY * dist,
      target[2] + dirZ * dist,
    ];
    const view = mat4LookAt(camPos, target, [0, 1, 0]);
    const proj = mat4Perspective((42 * Math.PI) / 180, aspect, this.radius * 0.02, this.radius * 20);
    const vp = mat4Mul(proj, view);
    this.lastVp = vp;
    this.lastCamPos = camPos;

    gl.uniform3fv(this.loc.uCamPos, camPos);
    gl.uniform3fv(this.loc.uSkinTint, this.skinTint);
    gl.uniform1f(this.loc.uSkinMix, this.skinMix);

    // Bind projective 3D surface decal uniforms using per-weapon CS2 receiver/slide zones
    const { min, max } = this.bbox || { min: [-1, -1, -1], max: [1, 1, 1] };
    const rail = this._weaponRailParams(min, max);
    const { longIsZ, centerLong, spanLong, centerY, spanY, centerThick, baseHalfSize } = rail;
    const safeHalfSize = Math.min(baseHalfSize, spanLong * 0.145);

    gl.uniform3f(this.loc.uDecalOrigin, centerLong, centerY, longIsZ ? 1.0 : 0.0);
    gl.uniform3f(this.loc.uDecalSpan, spanLong, spanY, centerThick);

    gl.activeTexture(gl.TEXTURE6);
    gl.bindTexture(gl.TEXTURE_2D, this.scratchesTex || this.blankTex);
    gl.uniform1i(this.loc.uScratchesTex, 6);

    gl.activeTexture(gl.TEXTURE7);
    gl.bindTexture(gl.TEXTURE_2D, this.patternTex || this.blankTex);
    gl.uniform1i(this.loc.uPatternTex, 7);
    gl.uniform1f(this.loc.uPaintStyle, this.paintStyle || 0.0);
    gl.uniform1f(this.loc.uHasPatternTex, this.patternTex ? 1.0 : 0.0);
    const cols = this.paintColors || [[0.5,0.5,0.5],[0.5,0.5,0.5],[0.5,0.5,0.5],[0.5,0.5,0.5]];
    gl.uniform3fv(this.loc.uColor0, cols[0]);
    gl.uniform3fv(this.loc.uColor1, cols[1]);
    gl.uniform3fv(this.loc.uColor2, cols[2]);
    gl.uniform3fv(this.loc.uColor3, cols[3]);
    const pt = this.patternTransform || [1.0, 0.0, 0.0, 0.0];
    gl.uniform4f(this.loc.uPatternTransform, pt[0], pt[1], pt[2], pt[3]);

    for (let i = 0; i < 5; i++) {
      const s = this.stickerSlots.find((item) => item.slot === i) || null;
      const entry = s ? this.stickerTexCache.get(`/api/sticker_vpk_png?def_index=${encodeURIComponent(s.def_index)}`) : null;
      const tex = entry ? (entry.tex || entry) : null;
      gl.activeTexture(gl.TEXTURE1 + i);
      gl.bindTexture(gl.TEXTURE_2D, tex || this.blankTex);
      gl.uniform1i(this.loc.uStTex[i], 1 + i);
      if (s && tex) {
        const cx = Math.max(-0.85, Math.min(0.85, s.x_offset || 0));
        const cy = Math.max(-0.55, Math.min(0.55, s.y_offset || 0));
        const hs = safeHalfSize * (s.scale || 1.0);
        const rad = ((s.rotation || 0) * Math.PI) / 180;
        gl.uniform4f(this.loc.uStParams[i], cx, cy, hs, rad);
        gl.uniform2f(this.loc.uStState[i], 1.0, s.wear || 0.0);
        gl.uniform1f(this.loc.uStFinish[i], this._detectStickerFinish(s.name));
        gl.uniform2f(this.loc.uStAlphaRange[i], entry.minA ?? 0.05, entry.maxA ?? 0.92);
      } else {
        gl.uniform4f(this.loc.uStParams[i], 0, 0, 0.01, 0);
        gl.uniform2f(this.loc.uStState[i], 0.0, 0.0);
        gl.uniform1f(this.loc.uStFinish[i], 0.0);
        gl.uniform2f(this.loc.uStAlphaRange[i], 0.05, 0.92);
      }
    }

    for (const m of this.meshes) {
      if (this.hasLegacyMesh && this.hasHdMesh) {
        if (this.useLegacyModel && m.isHd) continue;
        if (!this.useLegacyModel && m.isLegacy) continue;
      }
      const mvp = mat4Mul(vp, m.world);
      gl.uniformMatrix4fv(this.loc.uMvp, false, mvp);
      gl.uniformMatrix4fv(this.loc.uModel, false, m.world);
      gl.uniform3fv(this.loc.uBaseColor, m.baseColor);

      gl.bindBuffer(gl.ARRAY_BUFFER, m.posBuf);
      gl.enableVertexAttribArray(this.loc.aPos);
      gl.vertexAttribPointer(this.loc.aPos, 3, gl.FLOAT, false, 0, 0);

      if (m.normBuf && this.loc.aNorm >= 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, m.normBuf);
        gl.enableVertexAttribArray(this.loc.aNorm);
        gl.vertexAttribPointer(this.loc.aNorm, 3, gl.FLOAT, false, 0, 0);
      } else if (this.loc.aNorm >= 0) {
        gl.disableVertexAttribArray(this.loc.aNorm);
        gl.vertexAttrib3f(this.loc.aNorm, 0, 1, 0);
      }

      if (m.uvBuf && this.loc.aUv >= 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, m.uvBuf);
        gl.enableVertexAttribArray(this.loc.aUv);
        gl.vertexAttribPointer(this.loc.aUv, 2, gl.FLOAT, false, 0, 0);
      } else if (this.loc.aUv >= 0) {
        gl.disableVertexAttribArray(this.loc.aUv);
      }

      if (m.uv1Buf && this.loc.aUv1 >= 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, m.uv1Buf);
        gl.enableVertexAttribArray(this.loc.aUv1);
        gl.vertexAttribPointer(this.loc.aUv1, 2, gl.FLOAT, false, 0, 0);
      } else if (this.loc.aUv1 >= 0) {
        gl.disableVertexAttribArray(this.loc.aUv1);
        gl.vertexAttrib2f(this.loc.aUv1, 0, 0);
      }

      if (m.tanBuf && this.loc.aTangent >= 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, m.tanBuf);
        gl.enableVertexAttribArray(this.loc.aTangent);
        gl.vertexAttribPointer(this.loc.aTangent, 4, gl.FLOAT, false, 0, 0);
      } else if (this.loc.aTangent >= 0) {
        gl.disableVertexAttribArray(this.loc.aTangent);
        gl.vertexAttrib4f(this.loc.aTangent, 1, 0, 0, 1);
      }

      const activeTex = this.overrideTex || m.tex;
      if (activeTex) {
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, activeTex);
        gl.uniform1i(this.loc.uTex, 0);
        gl.uniform1f(this.loc.uHasTex, 1.0);
      } else {
        gl.uniform1f(this.loc.uHasTex, 0.0);
      }

      if (m.normTex && this.maxTexUnits > 8) {
        gl.activeTexture(gl.TEXTURE8);
        gl.bindTexture(gl.TEXTURE_2D, m.normTex);
        gl.uniform1i(this.loc.uNormTex, 8);
        gl.uniform1f(this.loc.uHasNormTex, 1.0);
      } else {
        gl.uniform1i(this.loc.uNormTex, 0);
        gl.uniform1f(this.loc.uHasNormTex, 0.0);
      }

      if (m.roughTex && this.maxTexUnits > 9) {
        gl.activeTexture(gl.TEXTURE9);
        gl.bindTexture(gl.TEXTURE_2D, m.roughTex);
        gl.uniform1i(this.loc.uRoughTex, 9);
        gl.uniform1f(this.loc.uHasRoughTex, 1.0);
      } else {
        gl.uniform1i(this.loc.uRoughTex, 0);
        gl.uniform1f(this.loc.uHasRoughTex, 0.0);
      }

      if (m.aoTex && this.maxTexUnits > 10) {
        gl.activeTexture(gl.TEXTURE10);
        gl.bindTexture(gl.TEXTURE_2D, m.aoTex);
        gl.uniform1i(this.loc.uAoTex, 10);
        gl.uniform1f(this.loc.uHasAoTex, 1.0);
      } else {
        gl.uniform1i(this.loc.uAoTex, 0);
        gl.uniform1f(this.loc.uHasAoTex, 0.0);
      }

      if (m.idxBuf) {
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, m.idxBuf);
        gl.drawElements(gl.TRIANGLES, m.idxCount, m.idxType, 0);
      } else {
        gl.drawArrays(gl.TRIANGLES, 0, m.vertCount);
      }
    }

    if (typeof this.onRender === "function") this.onRender();
  }
}

function mat4Identity() {
  return new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
}

function mat4Mul(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      o[c * 4 + r] =
        a[0 * 4 + r] * b[c * 4 + 0] +
        a[1 * 4 + r] * b[c * 4 + 1] +
        a[2 * 4 + r] * b[c * 4 + 2] +
        a[3 * 4 + r] * b[c * 4 + 3];
    }
  }
  return o;
}

function mat4FromTRS(t, q, s) {
  const tx = t ? t[0] : 0, ty = t ? t[1] : 0, tz = t ? t[2] : 0;
  const x = q ? q[0] : 0, y = q ? q[1] : 0, z = q ? q[2] : 0, w = q ? q[3] : 1;
  const sx = s ? s[0] : 1, sy = s ? s[1] : 1, sz = s ? s[2] : 1;
  const x2 = x + x, y2 = y + y, z2 = z + z;
  const xx = x * x2, xy = x * y2, xz = x * z2;
  const yy = y * y2, yz = y * z2, zz = z * z2;
  const wx = w * x2, wy = w * y2, wz = w * z2;
  return new Float32Array([
    (1 - (yy + zz)) * sx, (xy + wz) * sx, (xz - wy) * sx, 0,
    (xy - wz) * sy, (1 - (xx + zz)) * sy, (yz + wx) * sy, 0,
    (xz + wy) * sz, (yz - wx) * sz, (1 - (xx + yy)) * sz, 0,
    tx, ty, tz, 1,
  ]);
}

function mat4Perspective(fov, aspect, near, far) {
  const f = 1 / Math.tan(fov / 2);
  const nf = 1 / (near - far);
  return new Float32Array([
    f / aspect, 0, 0, 0,
    0, f, 0, 0,
    0, 0, (far + near) * nf, -1,
    0, 0, 2 * far * near * nf, 0,
  ]);
}

function mat4LookAt(eye, target, up) {
  const zx = eye[0] - target[0], zy = eye[1] - target[1], zz = eye[2] - target[2];
  const zl = Math.hypot(zx, zy, zz) || 1;
  const z0 = zx / zl, z1 = zy / zl, z2 = zz / zl;
  let xx = up[1] * z2 - up[2] * z1;
  let xy = up[2] * z0 - up[0] * z2;
  let xz = up[0] * z1 - up[1] * z0;
  const xl = Math.hypot(xx, xy, xz) || 1;
  xx /= xl; xy /= xl; xz /= xl;
  const yx = z1 * xz - z2 * xy;
  const yy = z2 * xx - z0 * xz;
  const yz = z0 * xy - z1 * xx;
  return new Float32Array([
    xx, yx, z0, 0,
    xy, yy, z1, 0,
    xz, yz, z2, 0,
    -(xx * eye[0] + xy * eye[1] + xz * eye[2]),
    -(yx * eye[0] + yy * eye[1] + yz * eye[2]),
    -(z0 * eye[0] + z1 * eye[1] + z2 * eye[2]),
    1,
  ]);
}

window.GlbViewer = GlbViewer;
