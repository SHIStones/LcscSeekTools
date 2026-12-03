//! The Preview tab's embedded SVG and 3D model viewer.
//!
//! Instead of scraping the public LCSC product webpage (whose static assets can
//! be blocked or fail to hydrate in an embedded browser), the viewer fetches the
//! symbol SVG, footprint SVG, and 3D OBJ directly from LCEDA endpoints and
//! renders them inside a self-contained WebView2 shell.
//!
//! WebView2 insists on being created together with a message loop. Running that
//! loop on GPUI's UI thread would re-enter GPUI while it is rendering, so the
//! WebView lives on a small dedicated thread with its own owned popup window;
//! that window follows the main window and is hidden whenever the Preview tab
//! is not active.

#[cfg(windows)]
mod platform {
    use std::num::NonZeroIsize;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::thread;
    use std::time::{Duration, Instant};

    use gpui_kit::{Bounds, Pixels, Window};
    use raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, ClientToScreen, HBRUSH, UpdateWindow};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GWL_EXSTYLE,
        GetClientRect, GetForegroundWindow, GetParent, GetWindowLongW, IsWindowVisible, MSG,
        PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
        SWP_NOZORDER, SetWindowPos, ShowWindow, TranslateMessage, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };
    use wry::dpi::{PhysicalPosition, PhysicalSize, Position, Size};

    const CLASS_NAME: &str = "LcscSeekToolsWebPreviewHost";

    /// Self-contained three-column viewer for Symbol SVG, Footprint SVG, and WebGL 3D OBJ.
    const PREVIEW_HTML: &str = r####"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<style>
  :root {
    --bg: #ffffff;
    --card-bg: #fafafa;
    --border: #e5e7eb;
    --text: #1f2937;
    --muted: #6b7280;
    --btn-bg: #ffffff;
    --btn-hover: #f3f4f6;
    --btn-border: #d1d5db;
    --studio-top: #f6f8fb;
    --studio-bot: #e9eef5;
  }
  body.dark {
    --bg: #141414;
    --card-bg: #1a1a1a;
    --border: #2a2a2a;
    --text: #e5e7eb;
    --muted: #9ca3af;
    --btn-bg: #242424;
    --btn-hover: #303030;
    --btn-border: #3a3a3a;
    --studio-top: #1f242c;
    --studio-bot: #14181f;
  }
  * { box-sizing: border-box; user-select: none; }
  html, body {
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: var(--bg);
    color: var(--text);
    font-family: "Segoe UI", "Microsoft YaHei UI", sans-serif;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 14px;
    width: 100%;
    height: 100%;
    padding: 16px;
  }
  .panel {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--card-bg);
    overflow: hidden;
  }
  .panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: 38px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    font-size: 13px;
    font-weight: 600;
    flex-shrink: 0;
  }
  .controls {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .ctrl-btn {
    height: 22px;
    min-width: 22px;
    padding: 0 6px;
    border: 1px solid var(--btn-border);
    border-radius: 4px;
    background: var(--btn-bg);
    color: var(--text);
    font-size: 12px;
    line-height: 20px;
    cursor: pointer;
  }
  .ctrl-btn:hover { background: var(--btn-hover); }
  .viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    cursor: grab;
  }
  .viewport:active { cursor: grabbing; }
  .viewport-sym {
    background-color: #ffffff;
    background-image:
      linear-gradient(to right, rgba(0, 0, 0, 0.045) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(0, 0, 0, 0.045) 1px, transparent 1px);
    background-size: 18px 18px;
  }
  .viewport-fp {
    background-color: #0b0e14;
    background-image:
      linear-gradient(to right, rgba(255, 255, 255, 0.06) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(255, 255, 255, 0.06) 1px, transparent 1px);
    background-size: 18px 18px;
  }
  .viewport-3d {
    background: linear-gradient(180deg, var(--studio-top) 0%, var(--studio-bot) 100%);
  }
  .svg-host, .svg-host svg {
    width: 100%;
    height: 100%;
    display: block;
  }
  .canvas-3d {
    width: 100%;
    height: 100%;
    display: block;
  }
  .empty {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
    text-align: center;
    font-size: 13px;
    color: var(--muted);
    cursor: default;
  }
  .viewport-fp .empty { color: #9ca3af; }
</style>
</head>
<body>
<div class="grid">
  <section class="panel">
    <div class="panel-head">
      <span>原理图符号</span>
      <div class="controls">
        <button class="ctrl-btn" id="sym-out" title="缩小">-</button>
        <button class="ctrl-btn" id="sym-in" title="放大">+</button>
        <button class="ctrl-btn" id="sym-reset" title="重置视角">重置</button>
      </div>
    </div>
    <div class="viewport viewport-sym" id="sym-view"></div>
  </section>
  <section class="panel">
    <div class="panel-head">
      <span>PCB封装</span>
      <div class="controls">
        <button class="ctrl-btn" id="fp-out" title="缩小">-</button>
        <button class="ctrl-btn" id="fp-in" title="放大">+</button>
        <button class="ctrl-btn" id="fp-reset" title="重置视角">重置</button>
      </div>
    </div>
    <div class="viewport viewport-fp" id="fp-view"></div>
  </section>
  <section class="panel">
    <div class="panel-head">
      <span>3D模型</span>
      <div class="controls">
        <button class="ctrl-btn" id="m3d-out" title="缩小">-</button>
        <button class="ctrl-btn" id="m3d-in" title="放大">+</button>
        <button class="ctrl-btn" id="m3d-reset" title="重置视角">重置</button>
      </div>
    </div>
    <div class="viewport viewport-3d" id="m3d-view"></div>
  </section>
</div>
<script>
(() => {
  let activeMeta = null;
  let objChunks = [];
  let svgCleanups = [];
  let model3dCleanup = null;

  const postIpc = (msg) => {
    const send = () => {
      if (window.ipc && window.ipc.postMessage) {
        window.ipc.postMessage(msg);
      } else {
        setTimeout(send, 50);
      }
    };
    send();
  };

  const renderEmpty = (container, text) => {
    container.innerHTML = '';
    const msg = document.createElement('div');
    msg.className = 'empty';
    msg.textContent = text;
    container.appendChild(msg);
  };

  const mountSvg = (container, svgStr, emptyText, btnPrefix) => {
    const inBtn = document.getElementById(btnPrefix + '-in');
    const outBtn = document.getElementById(btnPrefix + '-out');
    const resetBtn = document.getElementById(btnPrefix + '-reset');

    if (!svgStr || !svgStr.trim()) {
      renderEmpty(container, emptyText);
      inBtn.onclick = null;
      outBtn.onclick = null;
      resetBtn.onclick = null;
      return () => {};
    }

    container.innerHTML = '';
    const host = document.createElement('div');
    host.className = 'svg-host';
    const parsed = new DOMParser().parseFromString(svgStr, 'image/svg+xml');
    let svgEl = parsed && parsed.documentElement && parsed.documentElement.tagName.toLowerCase() === 'svg'
      ? document.importNode(parsed.documentElement, true)
      : null;

    if (!svgEl) {
      host.innerHTML = svgStr;
      svgEl = host.querySelector('svg');
    } else {
      host.appendChild(svgEl);
    }

    if (!svgEl) {
      renderEmpty(container, emptyText);
      return () => {};
    }

    container.appendChild(host);

    let baseBox = null;
    const vbAttr = svgEl.getAttribute('viewBox');
    if (vbAttr) {
      const parts = vbAttr.trim().split(/[\s,]+/).map(Number);
      if (parts.length === 4 && parts.every(Number.isFinite) && parts[2] > 0 && parts[3] > 0) {
        baseBox = { x: parts[0], y: parts[1], w: parts[2], h: parts[3] };
      }
    }
    if (!baseBox) {
      try {
        const bb = svgEl.getBBox();
        if (bb && bb.width > 0 && bb.height > 0) {
          baseBox = { x: bb.x, y: bb.y, w: bb.width, h: bb.height };
        }
      } catch (_) {}
    }
    if (!baseBox) {
      const w = parseFloat(svgEl.getAttribute('width')) || 300;
      const h = parseFloat(svgEl.getAttribute('height')) || 300;
      baseBox = { x: 0, y: 0, w, h };
    }

    const pad = Math.max(baseBox.w, baseBox.h) * 0.06;
    const initial = {
      x: baseBox.x - pad,
      y: baseBox.y - pad,
      w: baseBox.w + pad * 2,
      h: baseBox.h + pad * 2,
    };
    let box = { ...initial };

    svgEl.setAttribute('width', '100%');
    svgEl.setAttribute('height', '100%');
    svgEl.setAttribute('preserveAspectRatio', 'xMidYMid meet');

    const applyBox = () => {
      svgEl.setAttribute('viewBox', `${box.x} ${box.y} ${box.w} ${box.h}`);
    };
    applyBox();

    const zoomBy = (factor, normX = 0.5, normY = 0.5) => {
      const nextW = box.w * factor;
      const nextH = box.h * factor;
      if (nextW < initial.w * 0.04 || nextW > initial.w * 20) return;
      box = {
        x: box.x + (box.w - nextW) * normX,
        y: box.y + (box.h - nextH) * normY,
        w: nextW,
        h: nextH,
      };
      applyBox();
    };

    const onWheel = (e) => {
      e.preventDefault();
      const rect = container.getBoundingClientRect();
      const nx = rect.width > 0 ? (e.clientX - rect.left) / rect.width : 0.5;
      const ny = rect.height > 0 ? (e.clientY - rect.top) / rect.height : 0.5;
      zoomBy(e.deltaY > 0 ? 1.16 : 1 / 1.16, nx, ny);
    };

    let dragging = false;
    let lastX = 0;
    let lastY = 0;
    const onDown = (e) => {
      if (e.button !== 0) return;
      dragging = true;
      lastX = e.clientX;
      lastY = e.clientY;
    };
    const onMove = (e) => {
      if (!dragging) return;
      const rect = container.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const scale = Math.max(box.w / rect.width, box.h / rect.height);
      box.x -= (e.clientX - lastX) * scale;
      box.y -= (e.clientY - lastY) * scale;
      lastX = e.clientX;
      lastY = e.clientY;
      applyBox();
    };
    const onUp = () => { dragging = false; };

    container.addEventListener('wheel', onWheel, { passive: false });
    container.addEventListener('mousedown', onDown);
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);

    inBtn.onclick = () => zoomBy(1 / 1.25);
    outBtn.onclick = () => zoomBy(1.25);
    resetBtn.onclick = () => { box = { ...initial }; applyBox(); };

    return () => {
      container.removeEventListener('wheel', onWheel);
      container.removeEventListener('mousedown', onDown);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
  };

  const parseObjMesh = (text) => {
    const positions = [];
    const materials = [{ kd: [0.65, 0.68, 0.72], spec: 0.35 }];
    const matMap = new Map();
    let curMat = 0;
    let lastMat = 0;
    const tris = [];

    let minX = Infinity, minY = Infinity, minZ = Infinity;
    let maxX = -Infinity, maxY = -Infinity, maxZ = -Infinity;

    let pos = 0;
    const len = text.length;
    while (pos < len) {
      let nl = text.indexOf('\n', pos);
      if (nl === -1) nl = len;
      const line = text.slice(pos, nl).trim();
      pos = nl + 1;
      if (!line || line.charCodeAt(0) === 35) continue;

      const sp = line.indexOf(' ');
      const kw = sp === -1 ? line : line.slice(0, sp);
      if (kw === 'v') {
        const parts = line.slice(sp + 1).trim().split(/\s+/);
        if (parts.length >= 3) {
          const x = Number(parts[0]);
          const y = Number(parts[1]);
          const z = Number(parts[2]);
          if (Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z)) {
            // Rotate EasyEDA +Y up into +Z up while preserving handedness.
            const px = x, py = -z, pz = y;
            positions.push(px, py, pz);
            if (px < minX) minX = px; if (px > maxX) maxX = px;
            if (py < minY) minY = py; if (py > maxY) maxY = py;
            if (pz < minZ) minZ = pz; if (pz > maxZ) maxZ = pz;
          }
        }
      } else if (kw === 'f') {
        const parts = line.slice(sp + 1).trim().split(/\s+/);
        const vCount = (positions.length / 3) | 0;
        const corners = [];
        for (let i = 0; i < parts.length; i++) {
          const slash = parts[i].indexOf('/');
          const raw = parseInt(slash === -1 ? parts[i] : parts[i].slice(0, slash), 10);
          if (!Number.isFinite(raw)) continue;
          const idx = raw < 0 ? vCount + raw : raw - 1;
          if (idx >= 0 && idx < vCount) corners.push(idx);
        }
        for (let i = 1; i + 1 < corners.length; i++) {
          tris.push(corners[0], corners[i], corners[i + 1], curMat);
        }
      } else if (kw === 'newmtl') {
        const name = line.slice(sp + 1).trim() || ('m' + materials.length);
        const idx = materials.length;
        materials.push({ kd: [0.65, 0.68, 0.72], spec: 0.35 });
        matMap.set(name, idx);
        lastMat = idx;
        curMat = idx;
      } else if (kw === 'usemtl') {
        const name = line.slice(sp + 1).trim();
        if (matMap.has(name)) {
          curMat = matMap.get(name);
        } else {
          const idx = materials.length;
          materials.push({ kd: [0.65, 0.68, 0.72], spec: 0.35 });
          matMap.set(name, idx);
          curMat = idx;
        }
      } else if (kw === 'Kd') {
        const parts = line.slice(sp + 1).trim().split(/\s+/).map(Number);
        if (parts.length >= 3 && parts.slice(0, 3).every(Number.isFinite)) {
          materials[lastMat].kd = [parts[0], parts[1], parts[2]];
        }
      } else if (kw === 'Ks') {
        const parts = line.slice(sp + 1).trim().split(/\s+/).map(Number);
        if (parts.length >= 3 && parts.slice(0, 3).every(Number.isFinite)) {
          materials[lastMat].spec = (parts[0] + parts[1] + parts[2]) / 3;
        }
      }
    }

    const triCount = (tris.length / 4) | 0;
    if (triCount === 0 || !Number.isFinite(minX)) return null;

    const cx = (minX + maxX) * 0.5;
    const cy = (minY + maxY) * 0.5;
    const cz = (minZ + maxZ) * 0.5;
    const dx = maxX - minX, dy = maxY - minY, dz = maxZ - minZ;
    const radius = Math.sqrt(dx * dx + dy * dy + dz * dz) * 0.5 || 1;
    const invR = 1 / radius;

    // 10 floats per vertex: px, py, pz, nx, ny, nz, r, g, b, spec
    const buf = new Float32Array(triCount * 3 * 10);
    let out = 0;
    for (let t = 0; t < tris.length; t += 4) {
      const i0 = tris[t] * 3;
      const i1 = tris[t + 1] * 3;
      const i2 = tris[t + 2] * 3;
      const mat = materials[tris[t + 3]] || materials[0];

      const x0 = (positions[i0] - cx) * invR;
      const y0 = (positions[i0 + 1] - cy) * invR;
      const z0 = (positions[i0 + 2] - cz) * invR;
      const x1 = (positions[i1] - cx) * invR;
      const y1 = (positions[i1 + 1] - cy) * invR;
      const z1 = (positions[i1 + 2] - cz) * invR;
      const x2 = (positions[i2] - cx) * invR;
      const y2 = (positions[i2 + 1] - cy) * invR;
      const z2 = (positions[i2 + 2] - cz) * invR;

      const ux = x1 - x0, uy = y1 - y0, uz = z1 - z0;
      const vx = x2 - x0, vy = y2 - y0, vz = z2 - z0;
      let nx = uy * vz - uz * vy;
      let ny = uz * vx - ux * vz;
      let nz = ux * vy - uy * vx;
      const nl = Math.sqrt(nx * nx + ny * ny + nz * nz);
      if (nl > 1e-8) {
        nx /= nl; ny /= nl; nz /= nl;
      } else {
        nx = 0; ny = 0; nz = 1;
      }

      const r = mat.kd[0], g = mat.kd[1], b = mat.kd[2], spec = mat.spec;
      buf[out++] = x0; buf[out++] = y0; buf[out++] = z0; buf[out++] = nx; buf[out++] = ny; buf[out++] = nz; buf[out++] = r; buf[out++] = g; buf[out++] = b; buf[out++] = spec;
      buf[out++] = x1; buf[out++] = y1; buf[out++] = z1; buf[out++] = nx; buf[out++] = ny; buf[out++] = nz; buf[out++] = r; buf[out++] = g; buf[out++] = b; buf[out++] = spec;
      buf[out++] = x2; buf[out++] = y2; buf[out++] = z2; buf[out++] = nx; buf[out++] = ny; buf[out++] = nz; buf[out++] = r; buf[out++] = g; buf[out++] = b; buf[out++] = spec;
    }

    return { buf, vertexCount: triCount * 3 };
  };

  const mount3D = (container, objText) => {
    const inBtn = document.getElementById('m3d-in');
    const outBtn = document.getElementById('m3d-out');
    const resetBtn = document.getElementById('m3d-reset');

    if (!objText) {
      renderEmpty(container, '暂无 3D 模型');
      inBtn.onclick = null;
      outBtn.onclick = null;
      resetBtn.onclick = null;
      return () => {};
    }

    const mesh = parseObjMesh(objText);
    if (!mesh) {
      renderEmpty(container, '暂无 3D 模型');
      return () => {};
    }

    container.innerHTML = '';
    const canvas = document.createElement('canvas');
    canvas.className = 'canvas-3d';
    container.appendChild(canvas);

    const gl = canvas.getContext('webgl', { antialias: true, alpha: true })
      || canvas.getContext('experimental-webgl', { antialias: true, alpha: true });
    if (!gl) {
      renderEmpty(container, 'WebGL 不可用');
      return () => {};
    }

    const compileShader = (type, src) => {
      const s = gl.createShader(type);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      return s;
    };

    const vsSrc = `
      attribute vec3 aPos;
      attribute vec3 aNorm;
      attribute vec3 aColor;
      attribute float aSpec;
      uniform mat4 uMvp;
      uniform vec3 uEye;
      varying vec3 vNorm;
      varying vec3 vColor;
      varying vec3 vView;
      varying float vSpec;
      void main() {
        gl_Position = uMvp * vec4(aPos, 1.0);
        vNorm = aNorm;
        vColor = aColor;
        vView = uEye - aPos;
        vSpec = aSpec;
      }
    `;
    const fsSrc = `
      precision mediump float;
      varying vec3 vNorm;
      varying vec3 vColor;
      varying vec3 vView;
      varying float vSpec;
      void main() {
        vec3 n = normalize(vNorm);
        if (!gl_FrontFacing) n = -n;
        vec3 v = normalize(vView);
        vec3 l1 = normalize(vec3(0.45, -0.55, 0.72));
        vec3 l2 = normalize(vec3(-0.55, 0.45, 0.35));
        float d1 = max(dot(n, l1), 0.0);
        float d2 = max(dot(n, l2), 0.0);
        vec3 h1 = normalize(l1 + v);
        float s1 = pow(max(dot(n, h1), 0.0), 32.0);
        vec3 lit = vColor * (0.36 + 0.68 * d1 + 0.22 * d2) + vec3(0.32 * vSpec * s1);
        gl_FragColor = vec4(clamp(lit, 0.0, 1.0), 1.0);
      }
    `;

    const prog = gl.createProgram();
    const vs = compileShader(gl.VERTEX_SHADER, vsSrc);
    const fs = compileShader(gl.FRAGMENT_SHADER, fsSrc);
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    gl.useProgram(prog);

    const vbo = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.buf, gl.STATIC_DRAW);

    const stride = 40;
    const bindAttr = (name, size, offset) => {
      const loc = gl.getAttribLocation(prog, name);
      if (loc >= 0) {
        gl.enableVertexAttribArray(loc);
        gl.vertexAttribPointer(loc, size, gl.FLOAT, false, stride, offset);
      }
    };
    bindAttr('aPos', 3, 0);
    bindAttr('aNorm', 3, 12);
    bindAttr('aColor', 3, 24);
    bindAttr('aSpec', 1, 36);

    const uMvp = gl.getUniformLocation(prog, 'uMvp');
    const uEye = gl.getUniformLocation(prog, 'uEye');

    let cam = { yaw: -32, pitch: 28, zoom: 1.0, panX: 0, panY: 0 };
    let rafId = 0;

    const mulMat4 = (a, b) => {
      const out = new Float32Array(16);
      for (let col = 0; col < 4; col++) {
        for (let row = 0; row < 4; row++) {
          out[col * 4 + row] =
            a[row] * b[col * 4] +
            a[4 + row] * b[col * 4 + 1] +
            a[8 + row] * b[col * 4 + 2] +
            a[12 + row] * b[col * 4 + 3];
        }
      }
      return out;
    };

    const draw = () => {
      rafId = 0;
      const dpr = window.devicePixelRatio || 1;
      const w = Math.max(1, Math.round(container.clientWidth * dpr));
      const h = Math.max(1, Math.round(container.clientHeight * dpr));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      gl.viewport(0, 0, w, h);
      gl.enable(gl.DEPTH_TEST);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

      const yr = cam.yaw * Math.PI / 180;
      const pr = cam.pitch * Math.PI / 180;
      const dist = 2.9 / cam.zoom;
      const cp = Math.cos(pr), sp = Math.sin(pr);
      const sy = Math.sin(yr), cy = Math.cos(yr);

      const fx = -cp * sy, fy = cp * cy, fz = -sp;
      const rx = cy, ry = sy, rz = 0;
      const ux = -sp * sy, uy = sp * cy, uz = cp;

      const tx = -rx * cam.panX + ux * cam.panY;
      const ty = -ry * cam.panX + uy * cam.panY;
      const tz = -rz * cam.panX + uz * cam.panY;
      const ex = tx - fx * dist;
      const ey = ty - fy * dist;
      const ez = tz - fz * dist;

      const view = new Float32Array([
        rx, ux, -fx, 0,
        ry, uy, -fy, 0,
        rz, uz, -fz, 0,
        -(rx * ex + ry * ey + rz * ez),
        -(ux * ex + uy * ey + uz * ez),
        -(-fx * ex - fy * ey - fz * ez),
        1,
      ]);

      const aspect = w / h;
      const f = 1 / Math.tan((35 * Math.PI / 180) * 0.5);
      const near = 0.05, far = 40.0;
      const nf = 1 / (near - far);
      const proj = new Float32Array([
        f / aspect, 0, 0, 0,
        0, f, 0, 0,
        0, 0, (far + near) * nf, -1,
        0, 0, 2 * far * near * nf, 0,
      ]);

      gl.uniformMatrix4fv(uMvp, false, mulMat4(proj, view));
      gl.uniform3f(uEye, ex, ey, ez);
      gl.drawArrays(gl.TRIANGLES, 0, mesh.vertexCount);
    };

    const scheduleDraw = () => {
      if (!rafId) rafId = requestAnimationFrame(draw);
    };

    const ro = new ResizeObserver(scheduleDraw);
    ro.observe(container);

    let dragMode = null;
    let lastX = 0, lastY = 0;
    const onContext = (e) => e.preventDefault();
    const onDown = (e) => {
      dragMode = (e.button === 2 || e.shiftKey) ? 'pan' : 'orbit';
      lastX = e.clientX;
      lastY = e.clientY;
    };
    const onMove = (e) => {
      if (!dragMode) return;
      const dx = e.clientX - lastX;
      const dy = e.clientY - lastY;
      lastX = e.clientX;
      lastY = e.clientY;
      if (dragMode === 'orbit') {
        cam.yaw -= dx * 0.6;
        cam.pitch = Math.max(-89, Math.min(89, cam.pitch + dy * 0.6));
      } else {
        const panScale = 1.8 / (cam.zoom * Math.max(120, container.clientHeight));
        cam.panX += dx * panScale;
        cam.panY += dy * panScale;
      }
      scheduleDraw();
    };
    const onUp = () => { dragMode = null; };
    const onWheel = (e) => {
      e.preventDefault();
      const factor = e.deltaY > 0 ? 1 / 1.15 : 1.15;
      cam.zoom = Math.max(0.25, Math.min(10.0, cam.zoom * factor));
      scheduleDraw();
    };

    canvas.addEventListener('contextmenu', onContext);
    canvas.addEventListener('mousedown', onDown);
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
    canvas.addEventListener('wheel', onWheel, { passive: false });

    inBtn.onclick = () => { cam.zoom = Math.min(10.0, cam.zoom * 1.25); scheduleDraw(); };
    outBtn.onclick = () => { cam.zoom = Math.max(0.25, cam.zoom / 1.25); scheduleDraw(); };
    resetBtn.onclick = () => { cam = { yaw: -32, pitch: 28, zoom: 1.0, panX: 0, panY: 0 }; scheduleDraw(); };

    draw();

    return () => {
      if (rafId) cancelAnimationFrame(rafId);
      ro.disconnect();
      canvas.removeEventListener('contextmenu', onContext);
      canvas.removeEventListener('mousedown', onDown);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      canvas.removeEventListener('wheel', onWheel);
      gl.deleteBuffer(vbo);
      gl.deleteProgram(prog);
      gl.deleteShader(vs);
      gl.deleteShader(fs);
    };
  };

  window.__lcscPreviewBegin = (meta) => {
    activeMeta = meta;
    objChunks = [];
    document.body.classList.toggle('dark', Boolean(meta && meta.dark));
  };

  window.__lcscPreviewObjChunk = (chunk) => {
    objChunks.push(chunk);
  };

  window.__lcscPreviewCommit = (seq) => {
    for (const cleanup of svgCleanups) cleanup();
    svgCleanups = [];
    if (model3dCleanup) {
      model3dCleanup();
      model3dCleanup = null;
    }

    const meta = activeMeta || {};
    const notice = meta.svgNotice || '暂未绘制';
    svgCleanups.push(mountSvg(document.getElementById('sym-view'), meta.symbolSvg, notice, 'sym'));
    svgCleanups.push(mountSvg(document.getElementById('fp-view'), meta.footprintSvg, notice, 'fp'));
    const objText = meta.hasObj && objChunks.length > 0 ? objChunks.join('') : null;
    objChunks = [];
    model3dCleanup = mount3D(document.getElementById('m3d-view'), objText);

    postIpc('lcscseektools-preview-ready:' + seq);
  };

  postIpc('lcscseektools-preview-shell-ready');
})();
</script>
</body>
</html>"####;

    #[derive(Clone, Debug)]
    struct PixelBounds {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }

    enum Command {
        Show {
            id: String,
            bounds: PixelBounds,
            visible: bool,
            dark: bool,
        },
        /// Load the id again, keeping the window where it is.
        Reload(String),
        Hide,
    }

    static CHANNEL: OnceLock<Sender<Command>> = OnceLock::new();
    static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);
    static ACTIVE_SEQ: AtomicU64 = AtomicU64::new(0);
    static SHELL_READY: AtomicBool = AtomicBool::new(false);
    /// Whether the panels for the id on screen have finished rendering.
    ///
    /// The Preview tab draws its own "loading" line under the child window
    /// until this flips, so the user sees a reason for the empty area rather
    /// than a blank rectangle.
    static PAGE_READY: AtomicBool = AtomicBool::new(false);

    fn set_error(message: Option<String>) {
        if let Ok(mut slot) = LAST_ERROR.lock() {
            *slot = message;
        }
    }

    pub fn last_error() -> Option<String> {
        LAST_ERROR.lock().ok().and_then(|slot| slot.clone())
    }

    /// Whether the panels for the id on screen have finished loading.
    pub fn is_ready() -> bool {
        PAGE_READY.load(Ordering::SeqCst)
    }

    fn start_fetch(
        id: &str,
        fetch_tx: &Sender<(u64, Result<crate::lceda::PreviewData, String>)>,
    ) -> u64 {
        let seq = ACTIVE_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
        PAGE_READY.store(false, Ordering::SeqCst);
        set_error(None);
        let id = id.to_string();
        let tx = fetch_tx.clone();
        let _ = thread::Builder::new()
            .name("lcscseektools-preview-fetch".to_string())
            .spawn(move || {
                let result = crate::lceda::fetch_preview_data_blocking(&id)
                    .map_err(|error| error.to_string());
                let _ = tx.send((seq, result));
            });
        seq
    }

    fn push_preview_to_webview(webview: &wry::WebView, seq: u64, data: &crate::lceda::PreviewData) {
        let meta = serde_json::json!({
            "seq": seq,
            "id": data.lcsc_id,
            "title": data.title,
            "dark": crate::ui::theme::is_dark_mode(),
            "symbolSvg": data.symbol_svg,
            "footprintSvg": data.footprint_svg,
            "hasObj": data.obj_text.is_some(),
            "svgNotice": data.svg_notice,
        });
        if let Ok(meta_json) = serde_json::to_string(&meta) {
            let _ = webview.evaluate_script(&format!("window.__lcscPreviewBegin({meta_json});"));
        }
        if let Some(obj_text) = &data.obj_text {
            const CHUNK_BYTES: usize = 256 * 1024;
            let mut start = 0;
            while start < obj_text.len() {
                let mut end = (start + CHUNK_BYTES).min(obj_text.len());
                while end < obj_text.len() && !obj_text.is_char_boundary(end) {
                    end -= 1;
                }
                if end == start {
                    end = obj_text.len();
                }
                if let Ok(chunk_json) = serde_json::to_string(&obj_text[start..end]) {
                    let _ = webview
                        .evaluate_script(&format!("window.__lcscPreviewObjChunk({chunk_json});"));
                }
                start = end;
            }
        }
        let _ = webview.evaluate_script(&format!("window.__lcscPreviewCommit({seq});"));
    }

    fn app_hwnd(window: &Window) -> Result<isize, String> {
        let handle =
            HasWindowHandle::window_handle(window).map_err(|error| format!("{error:?}"))?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get()),
            _ => Err("the application window is not a Win32 window".to_string()),
        }
    }

    fn pixel_bounds(bounds: Bounds<Pixels>, scale: f32) -> PixelBounds {
        PixelBounds {
            x: (bounds.origin.x.as_f32() * scale).round() as i32,
            y: (bounds.origin.y.as_f32() * scale).round() as i32,
            width: (bounds.size.width.as_f32() * scale).round().max(1.0) as i32,
            height: (bounds.size.height.as_f32() * scale).round().max(1.0) as i32,
        }
    }

    fn client_origin(app: HWND) -> Option<(i32, i32)> {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut point = POINT { x: 0, y: 0 };
        let ok = unsafe { GetClientRect(app, &mut rect) };
        if ok == 0 || rect.right <= rect.left || rect.bottom <= rect.top {
            return None;
        }
        let ok = unsafe { ClientToScreen(app, &mut point) };
        if ok == 0 {
            return None;
        }
        Some((point.x, point.y))
    }

    fn physical_rect(width: i32, height: i32) -> wry::Rect {
        wry::Rect {
            position: Position::Physical(PhysicalPosition::new(0, 0)),
            size: Size::Physical(PhysicalSize::new(width.max(1) as u32, height.max(1) as u32)),
        }
    }

    /// Whether LcscSeekTools, or the browser window it owns, is the window in front.
    fn app_in_front(app: HWND) -> bool {
        let front = unsafe { GetForegroundWindow() };
        !front.is_null() && (front == app || unsafe { GetParent(front) } == app)
    }

    /// Whether the user pinned the window above everything else. A pinned app is
    /// treated as "in front" so the browser keeps sitting over its own surface.
    fn app_pinned(app: HWND) -> bool {
        let style = unsafe { GetWindowLongW(app, GWL_EXSTYLE) } as u32;
        style & WS_EX_TOPMOST != 0
    }

    /// Moves the browser window over the page area.
    ///
    /// `hWndInsertAfter = NULL` is `HWND_TOP`, so a bare `SetWindowPos` lifts the
    /// browser above every other application on each follow tick — that is what
    /// made LcscSeekTools look permanently pinned. The browser only has to sit above
    /// GPUI's own composited surface while LcscSeekTools is the active app, or while the
    /// user has pinned the window; once another window comes forward it must be
    /// free to fall behind.
    fn place_host(host: HWND, app: HWND, x: i32, y: i32, width: i32, height: i32) {
        let mut flags = SWP_NOACTIVATE;
        if !app_in_front(app) && !app_pinned(app) {
            flags |= SWP_NOZORDER;
        }
        unsafe {
            SetWindowPos(host, std::ptr::null_mut(), x, y, width, height, flags);
        }
    }

    struct RawWindow(isize);

    impl HasWindowHandle for RawWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let handle =
                Win32WindowHandle::new(NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn utf16(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create_host(app: HWND, bounds: &PixelBounds) -> Option<HWND> {
        let class_name = utf16(CLASS_NAME);
        let title = utf16("LcscSeekTools Web preview");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        if instance.is_null() {
            return None;
        }

        let mut class = unsafe { std::mem::zeroed::<WNDCLASSW>() };
        class.style = CS_HREDRAW | CS_VREDRAW;
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = instance;
        class.hbrBackground = (COLOR_WINDOW + 1) as HBRUSH;
        class.lpszClassName = class_name.as_ptr();
        unsafe {
            RegisterClassW(&class);
        }

        let (origin_x, origin_y) = client_origin(app)?;
        let host = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                origin_x + bounds.x,
                origin_y + bounds.y,
                bounds.width,
                bounds.height,
                app,
                std::ptr::null_mut(),
                instance,
                std::ptr::null_mut(),
            )
        };
        if host.is_null() {
            return None;
        }
        unsafe {
            UpdateWindow(host);
        }
        Some(host)
    }

    fn run(
        app: isize,
        initial_id: String,
        initial_bounds: PixelBounds,
        initial_visible: bool,
        receiver: Receiver<Command>,
    ) {
        let app = app as HWND;
        unsafe {
            let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        }
        let Some(host) = create_host(app, &initial_bounds) else {
            set_error(Some(
                "could not create the embedded browser window".to_string(),
            ));
            return;
        };

        let mut current_id = initial_id.clone();
        let mut bounds = initial_bounds;
        let mut visible = initial_visible;
        let mut last_dark = crate::ui::theme::is_dark_mode();
        let mut last_position = (0, 0);
        let mut last_follow = Instant::now();
        let mut page_ready = false;
        let mut host_visible = false;

        SHELL_READY.store(false, Ordering::SeqCst);
        let (fetch_tx, fetch_rx) =
            mpsc::channel::<(u64, Result<crate::lceda::PreviewData, String>)>();
        let mut active_seq = start_fetch(&initial_id, &fetch_tx);
        let mut ready_bundle: Option<(u64, crate::lceda::PreviewData)> = None;
        let mut pushed_seq: u64 = 0;

        let webview = match wry::WebViewBuilder::new()
            .with_html(PREVIEW_HTML)
            .with_bounds(physical_rect(bounds.width, bounds.height))
            .with_ipc_handler(move |request: wry::http::Request<String>| {
                let body = request.body().trim();
                if body == "lcscseektools-preview-shell-ready" {
                    SHELL_READY.store(true, Ordering::SeqCst);
                } else if let Some(seq_str) = body.strip_prefix("lcscseektools-preview-ready:") {
                    if let Ok(seq) = seq_str.parse::<u64>() {
                        if seq == ACTIVE_SEQ.load(Ordering::SeqCst) {
                            PAGE_READY.store(true, Ordering::SeqCst);
                        }
                    }
                }
            })
            .with_devtools(cfg!(debug_assertions))
            .build_as_child(&RawWindow(host as isize))
        {
            Ok(webview) => Some(webview),
            Err(error) => {
                set_error(Some(error.to_string()));
                None
            }
        };

        let mut message = unsafe { std::mem::zeroed::<MSG>() };
        loop {
            let mut handled = false;
            while let Ok(command) = receiver.try_recv() {
                handled = true;
                match command {
                    Command::Show {
                        id,
                        bounds: next,
                        visible: next_visible,
                        dark,
                    } => {
                        bounds = next;
                        visible = next_visible;
                        if let Some(webview) = webview.as_ref() {
                            if current_id != id {
                                current_id = id;
                                page_ready = false;
                                host_visible = false;
                                ready_bundle = None;
                                unsafe {
                                    ShowWindow(host, SW_HIDE);
                                }
                                active_seq = start_fetch(&current_id, &fetch_tx);
                            }
                            if dark != last_dark {
                                last_dark = dark;
                                if SHELL_READY.load(Ordering::SeqCst) {
                                    let _ = webview.evaluate_script(&format!(
                                        "document.body.classList.toggle('dark', {dark});"
                                    ));
                                }
                            }
                            let _ = webview.set_bounds(physical_rect(bounds.width, bounds.height));
                        }
                        if let Some((origin_x, origin_y)) = client_origin(app) {
                            let x = origin_x + bounds.x;
                            let y = origin_y + bounds.y;
                            last_position = (x, y);
                            place_host(host, app, x, y, bounds.width, bounds.height);
                        }
                    }
                    Command::Reload(id) => {
                        current_id = id;
                        page_ready = false;
                        host_visible = false;
                        ready_bundle = None;
                        unsafe {
                            ShowWindow(host, SW_HIDE);
                        }
                        active_seq = start_fetch(&current_id, &fetch_tx);
                    }
                    Command::Hide => {
                        visible = false;
                        host_visible = false;
                        unsafe {
                            ShowWindow(host, SW_HIDE);
                        }
                    }
                }
            }

            while let Ok((seq, result)) = fetch_rx.try_recv() {
                handled = true;
                if seq != active_seq {
                    continue;
                }
                match result {
                    Ok(data) => {
                        set_error(None);
                        ready_bundle = Some((seq, data));
                    }
                    Err(error) => {
                        set_error(Some(error));
                        ready_bundle = None;
                        page_ready = false;
                        PAGE_READY.store(false, Ordering::SeqCst);
                    }
                }
            }

            if SHELL_READY.load(Ordering::SeqCst) {
                if let (Some(webview), Some((seq, data))) =
                    (webview.as_ref(), ready_bundle.as_ref())
                {
                    if *seq == active_seq && pushed_seq != *seq {
                        pushed_seq = *seq;
                        push_preview_to_webview(webview, *seq, data);
                    }
                }
            }

            while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0
            {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }

            if !page_ready && PAGE_READY.load(Ordering::SeqCst) {
                page_ready = true;
            }
            let should_show = visible && page_ready;
            if should_show != host_visible {
                host_visible = should_show;
                unsafe {
                    ShowWindow(
                        host,
                        if should_show {
                            SW_SHOWNOACTIVATE
                        } else {
                            SW_HIDE
                        },
                    );
                }
            }

            if visible && last_follow.elapsed() >= Duration::from_millis(120) {
                last_follow = Instant::now();
                if let Some((origin_x, origin_y)) = client_origin(app) {
                    let next = (origin_x + bounds.x, origin_y + bounds.y);
                    if next != last_position {
                        last_position = next;
                        place_host(host, app, next.0, next.1, bounds.width, bounds.height);
                    }
                }
            }

            if !handled {
                thread::sleep(Duration::from_millis(8));
            }
        }
    }

    fn ensure_thread(app: isize, id: String, bounds: PixelBounds, visible: bool) {
        let first = CHANNEL.get().is_none();
        if first {
            let (sender, receiver) = mpsc::channel::<Command>();
            let _ = CHANNEL.set(sender);
            let run_id = id.clone();
            let run_bounds = bounds.clone();
            let spawned = thread::Builder::new()
                .name("lcscseektools-webview".to_string())
                .spawn(move || run(app, run_id, run_bounds, visible, receiver));
            if spawned.is_err() {
                set_error(Some(
                    "could not start the embedded browser thread".to_string(),
                ));
            }
            return;
        }
        if let Some(sender) = CHANNEL.get() {
            let _ = sender.send(Command::Show {
                id,
                bounds,
                visible,
                dark: crate::ui::theme::is_dark_mode(),
            });
        }
    }

    pub fn show(window: &mut Window, id: &str, bounds: Bounds<Pixels>) -> Result<(), String> {
        let hwnd = app_hwnd(window)?;
        // The Preview page calls this on every render. Once the main window is
        // hidden behind the tray, GPUI can still render, and without this guard
        // the native browser window is shown again and left floating on the
        // desktop on its own — a large white rectangle with a heavy DWM shadow.
        if unsafe { IsWindowVisible(hwnd as *mut core::ffi::c_void) } == 0 {
            return Ok(());
        }
        let scale = window.scale_factor();
        let bounds = pixel_bounds(bounds, scale);
        ensure_thread(hwnd, id.to_string(), bounds, true);
        Ok(())
    }

    /// Warm WebView2 and the default preview while the user is still on
    /// another page, so the first visit to the Preview tab can show the
    /// already-loaded dialog instead of paying the cold-start cost there.
    pub fn preload(window: &mut Window, id: &str, bounds: Bounds<Pixels>) -> Result<(), String> {
        if CHANNEL.get().is_some() {
            return Ok(());
        }
        let hwnd = app_hwnd(window)?;
        let scale = window.scale_factor();
        let bounds = pixel_bounds(bounds, scale);
        ensure_thread(hwnd, id.to_string(), bounds, false);
        Ok(())
    }

    /// Loads the id again, the way the Preview tab's refresh button asks for.
    pub fn reload(id: &str) -> Result<(), String> {
        if let Some(sender) = CHANNEL.get() {
            let _ = sender.send(Command::Reload(id.to_string()));
        }
        Ok(())
    }

    pub fn hide() {
        if let Some(sender) = CHANNEL.get() {
            let _ = sender.send(Command::Hide);
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use gpui_kit::{Bounds, Pixels, Window};

    pub fn show(_window: &mut Window, _id: &str, _bounds: Bounds<Pixels>) -> Result<(), String> {
        Err("The embedded web preview is available on Windows only.".to_string())
    }

    pub fn preload(_window: &mut Window, _id: &str, _bounds: Bounds<Pixels>) -> Result<(), String> {
        Err("The embedded web preview is available on Windows only.".to_string())
    }

    pub fn reload(_id: &str) -> Result<(), String> {
        Err("The embedded web preview is available on Windows only.".to_string())
    }

    pub fn hide() {}

    pub fn last_error() -> Option<String> {
        None
    }

    /// Nothing loads here, so the page must not wait for a preview that will
    /// never arrive; the platform error is the thing to show.
    pub fn is_ready() -> bool {
        true
    }
}

pub use platform::{hide, is_ready, last_error, preload, reload, show};
