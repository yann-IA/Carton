// The model in 3D, folding from its flat sheets. Plain WebGL, so the page needs nothing else.
const V = {
  add: (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]],
  sub: (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]],
  mul: (a, s) => [a[0] * s, a[1] * s, a[2] * s],
  dot: (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2],
  cross: (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]],
  norm: a => V.mul(a, 1 / (Math.hypot(...a) || 1)),
};

// Rotations as quaternions [x, y, z, w]; a pose is { q, t }.
const qmul = (a, b) => [
  a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
  a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
  a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
  a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
];
const qrot = (q, v) => {
  const t = V.mul(V.cross(q, v), 2);
  return V.add(V.add(v, V.mul(t, q[3])), V.cross(q, t));
};
const place = (p, v) => V.add(qrot(p.q, v), p.t);
const after = (a, b) => ({ q: qmul(a.q, b.q), t: place(a, b.t) });
const around = (a, b, angle) => {
  const u = V.norm(V.sub(b, a)), s = Math.sin(angle / 2);
  const q = [u[0] * s, u[1] * s, u[2] * s, Math.cos(angle / 2)];
  return { q, t: V.sub(a, qrot(q, a)) };
};
// Columns x, y, z → quaternion.
const fromAxes = (x, y, z) => {
  const m = x[0] + y[1] + z[2];
  let q;
  if (m > 0) { const s = Math.sqrt(m + 1) * 2; q = [(y[2] - z[1]) / s, (z[0] - x[2]) / s, (x[1] - y[0]) / s, s / 4]; }
  else if (x[0] > y[1] && x[0] > z[2]) { const s = Math.sqrt(1 + x[0] - y[1] - z[2]) * 2; q = [s / 4, (y[0] + x[1]) / s, (z[0] + x[2]) / s, (y[2] - z[1]) / s]; }
  else if (y[1] > z[2]) { const s = Math.sqrt(1 + y[1] - x[0] - z[2]) * 2; q = [(y[0] + x[1]) / s, s / 4, (z[1] + y[2]) / s, (z[0] - x[2]) / s]; }
  else { const s = Math.sqrt(1 + z[2] - x[0] - y[1]) * 2; q = [(z[0] + x[2]) / s, (z[1] + y[2]) / s, s / 4, (x[1] - y[0]) / s]; }
  return q;
};
const slerp = (a, b, t) => {
  let d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
  if (d < 0) { b = b.map(x => -x); d = -d; }
  let [u, v] = [1 - t, t];
  if (d < 0.9995) { const w = Math.acos(d), s = Math.sin(w); u = Math.sin((1 - t) * w) / s; v = Math.sin(t * w) / s; }
  const q = a.map((x, i) => x * u + b[i] * v), l = Math.hypot(...q);
  return q.map(x => x / l);
};
// The motion bringing polygon `from` onto the congruent polygon `to`.
const match = (from, to) => {
  let best = [0, 1, 2], most = -1;
  for (let i = 1; i < from.length; i++) for (let j = i + 1; j < from.length; j++) {
    const a = Math.hypot(...V.cross(V.sub(from[i], from[0]), V.sub(from[j], from[0])));
    if (a > most) { most = a; best = [0, i, j]; }
  }
  const axes = p => {
    const [a, b, c] = best.map(i => p[i]);
    const x = V.norm(V.sub(b, a)), z = V.norm(V.cross(x, V.sub(c, a)));
    return fromAxes(x, V.cross(z, x), z);
  };
  const f = axes(from), g = axes(to);
  const q = qmul(g, [-f[0], -f[1], -f[2], f[3]]);
  return { q, t: V.sub(to[best[0]], qrot(q, from[best[0]])) };
};

class View3D {
  constructor(canvas) {
    this.canvas = canvas;
    this.yaw = 0.7; this.pitch = 0.42; this.zoom = 1; this.fold = 1; this.lit = -1; this.colors = true;
    const gl = this.gl = canvas.getContext('webgl', { antialias: true, alpha: true, premultipliedAlpha: true, preserveDrawingBuffer: true });
    if (!gl) return;
    gl.getExtension('OES_standard_derivatives');
    const shader = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
    const p = this.program = gl.createProgram();
    gl.attachShader(p, shader(gl.VERTEX_SHADER, `
      attribute vec3 pos; attribute vec4 col; uniform mat4 mvp; uniform float bias; varying vec4 c; varying vec3 w;
      void main() { c = col; w = pos; gl_Position = mvp * vec4(pos, 1.0); gl_Position.z -= bias * gl_Position.w; }`));
    gl.attachShader(p, shader(gl.FRAGMENT_SHADER, `
      #extension GL_OES_standard_derivatives : enable
      precision highp float; varying vec4 c; varying vec3 w; uniform float lit; uniform vec3 eye;
      void main() {
        if (lit < 0.5) { gl_FragColor = vec4(c.rgb * c.a, c.a); return; }
        vec3 n = normalize(cross(dFdx(w), dFdy(w)));
        if (dot(n, eye - w) < 0.0) n = -n;
        float sun = max(dot(n, normalize(vec3(-0.45, 0.8, 0.5))), 0.0);
        float sky = 0.5 + 0.5 * n.y;
        vec3 base = gl_FrontFacing ? c.rgb : vec3(0.93, 0.89, 0.8);
        gl_FragColor = vec4(base * (vec3(0.50, 0.46, 0.44) + sky * vec3(0.10, 0.12, 0.16) + sun * vec3(0.46, 0.43, 0.38)), 1.0);
      }`));
    gl.linkProgram(p); gl.useProgram(p);
    this.loc = { pos: gl.getAttribLocation(p, 'pos'), col: gl.getAttribLocation(p, 'col') };
    for (const u of ['mvp', 'bias', 'lit', 'eye']) this.loc[u] = gl.getUniformLocation(p, u);
    this.buf = gl.createBuffer();
    gl.enable(gl.DEPTH_TEST); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.onhover = () => {};
    this.listen();
    new ResizeObserver(() => this.draw()).observe(canvas);
  }

  listen() {
    const c = this.canvas, at = new Map();
    let gap = 0;
    c.addEventListener('pointerdown', e => { at.set(e.pointerId, [e.clientX, e.clientY]); c.setPointerCapture(e.pointerId); });
    c.addEventListener('pointermove', e => {
      const p = at.get(e.pointerId);
      if (!p) return this.onhover(this.pick(e));
      if (at.size === 1) {
        this.yaw -= (e.clientX - p[0]) * 0.009;
        this.pitch = Math.max(-1.5, Math.min(1.55, this.pitch + (e.clientY - p[1]) * 0.009));
      }
      at.set(e.pointerId, [e.clientX, e.clientY]);
      if (at.size === 2) {
        const [a, b] = [...at.values()], d = Math.hypot(a[0] - b[0], a[1] - b[1]);
        if (gap) this.scale(d / gap);
        gap = d;
      }
      this.draw();
    });
    const up = e => { at.delete(e.pointerId); gap = 0; };
    c.addEventListener('pointerup', up); c.addEventListener('pointercancel', up);
    c.addEventListener('pointerleave', () => this.onhover(-1));
    c.addEventListener('wheel', e => { e.preventDefault(); this.scale(Math.exp(-e.deltaY * 0.0012)); this.draw(); }, { passive: false });
    c.addEventListener('keydown', e => {
      const d = { ArrowLeft: [-0.15, 0], ArrowRight: [0.15, 0], ArrowUp: [0, 0.15], ArrowDown: [0, -0.15] }[e.key];
      if (!d) return;
      e.preventDefault(); this.yaw += d[0]; this.pitch = Math.max(-1.5, Math.min(1.55, this.pitch + d[1])); this.draw();
    });
  }
  scale(f) { this.zoom = Math.max(0.3, Math.min(8, this.zoom * f)); }

  // `offset(sheet)` places the sheets next to each other (mm).
  set(layout, offset) {
    this.layout = layout;
    const { mesh, faces, pieces } = layout;
    const pts = faces.map(f => { const o = offset(pieces[f.piece].sheet); return f.pts.map(p => [p[0] + o, 0, -p[1]]); });
    let lo = [1e9, 1e9], hi = [-1e9, -1e9];
    for (const p of pts.flat()) { lo = [Math.min(lo[0], p[0]), Math.min(lo[1], p[2])]; hi = [Math.max(hi[0], p[0]), Math.max(hi[1], p[2])]; }
    const c = [(lo[0] + hi[0]) / 2, 0, (lo[1] + hi[1]) / 2];
    this.flat = pts.map(p => p.map(q => V.sub(q, c)));
    this.flatSize = Math.hypot(hi[0] - lo[0], hi[1] - lo[1]);
    this.height = layout.size[1];
    this.size = Math.hypot(...layout.size);
    const to3 = (p, o) => V.sub([p[0] + o, 0, -p[1]], c);
    this.hinges = faces.map(f => { const o = offset(pieces[f.piece].sheet); return f.hinge.map(p => to3(p, o)); });
    this.tabs = layout.tabs.map(t => ({ face: t.face, angle: t.angle, piece: t.piece, pts: t.poly.map(p => to3(p, offset(pieces[t.piece].sheet))) }));
    this.homes = pieces.map(p => { const r = p.faces[0]; return match(this.flat[r], mesh.faces[r].v.map(v => mesh.verts[v])); });
    this.tris = this.flat.map((p, i) => triangles(faces[i].pts));
    this.draw();
  }

  pose() {
    const { layout: l, fold: t } = this, poses = [];
    const ease = t * t * (3 - 2 * t);
    l.pieces.forEach((p, k) => {
      const home = this.homes[k], root = p.faces[0], n = p.faces.length;
      const q = slerp([0, 0, 0, 1], home.q, ease);
      // Travel by the middle of the first face, over a small hop.
      const m = V.mul(this.flat[root].reduce(V.add), 1 / this.flat[root].length);
      const to = place(home, m), hop = Math.sin(ease * Math.PI) * this.size * 0.12 * (1 + (k % 5) * 0.15);
      const at = V.add(V.add(V.mul(m, 1 - ease), V.mul(to, ease)), [0, hop, 0]);
      poses[root] = { q, t: V.sub(at, qrot(q, m)) };
      for (let i = 1; i < n; i++) {
        const f = p.faces[i], x = l.faces[f], [a, b] = this.hinges[f];
        poses[f] = after(poses[x.parent], around(a, b, x.angle * ease));
      }
    });
    return poses;
  }

  build() {
    const { layout: l } = this, poses = this.pose(), solid = [], shade = [], lines = [];
    this.world = this.flat.map((p, f) => p.map(q => place(poses[f], q)));
    const low = Math.min(0, ...this.world.map(p => Math.min(...p.map(q => q[1]))));
    this.ground = low - this.size * 0.004;
    const put = (out, p, c) => out.push(p[0], p[1], p[2], ...c);
    const sun = q => { const h = q[1] - this.ground; return [q[0] + h * 0.56, this.ground, q[2] - h * 0.62]; };
    const color = f => {
      if (l.faces[f].piece === this.lit) return [1, 0.82, 0.25, 1];
      const c = this.colors && l.mesh.faces[f].c;
      return c ? [c[0] / 255, c[1] / 255, c[2] / 255, 1] : [0.99, 0.98, 0.95, 1];
    };
    this.world.forEach((p, f) => {
      const c = color(f);
      for (const t of this.tris[f]) for (const i of t) { put(solid, p[i], c); put(shade, sun(p[i]), [0.58, 0.40, 0.21, 1]); }
      for (let i = 0; i < p.length; i++) { put(lines, p[i], [0.12, 0.08, 0.04, 0.5]); put(lines, p[(i + 1) % p.length], [0.12, 0.08, 0.04, 0.5]); }
    });
    if (this.fold < 0.985) for (const t of this.tabs) {
      const tilt = after(poses[t.face], around(t.pts[0], t.pts[3], t.angle * this.fold + 0.12 * this.fold));
      const p = t.pts.map(q => place(tilt, q));
      for (const i of [0, 1, 2, 0, 2, 3]) put(solid, p[i], [0.95, 0.87, 0.71, 1]);
    }
    return { solid, shade, lines };
  }

  camera() {
    const { canvas: c } = this, t = this.fold, w = c.width / c.height;
    const ease = t * t * (3 - 2 * t);
    const span = (this.flatSize * (1 - ease) + this.size * ease) / Math.min(1, w * 1.05) * 1.02;
    const tan = Math.tan(0.24), d = span / 2 / tan / this.zoom * 1.1;
    const pitch = this.pitch * ease + 1.35 * (1 - ease), yaw = this.yaw * ease;
    const target = [0, this.height * 0.5 * ease, 0];
    const dir = [Math.sin(yaw) * Math.cos(pitch), Math.sin(pitch), Math.cos(yaw) * Math.cos(pitch)];
    const eye = V.add(target, V.mul(dir, d));
    const z = dir, x = V.norm([Math.cos(yaw), 0, -Math.sin(yaw)]), y = V.cross(z, x);
    // The model stands a little low, below its name.
    const near = d * 0.05, far = d * 6 + this.flatSize * 2, f = 1 / tan;
    const view = v => [V.dot(v, x), V.dot(v, y), V.dot(v, z)];
    const e = view(eye), A = -(far + near) / (far - near), B = -2 * far * near / (far - near), shift = 0.1;
    const m = new Float32Array([
      x[0] * f / w, y[0] * f + z[0] * shift, z[0] * A, -z[0],
      x[1] * f / w, y[1] * f + z[1] * shift, z[1] * A, -z[1],
      x[2] * f / w, y[2] * f + z[2] * shift, z[2] * A, -z[2],
      -e[0] * f / w, -e[1] * f - e[2] * shift, -e[2] * A + B, e[2],
    ]);
    return { m, eye, x, y, z, tan, w, shift };
  }

  draw() { if (!this.raf) this.raf = requestAnimationFrame(() => { this.raf = 0; this.render(); }); }

  render() {
    const { gl, canvas: c, loc } = this;
    if (!gl || !this.layout) return;
    const r = Math.min(2, devicePixelRatio || 1), w = Math.round(c.clientWidth * r), h = Math.round(c.clientHeight * r);
    if (!w || !h) return;
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
    gl.viewport(0, 0, w, h); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    const cam = this.camera(), { solid, shade, lines } = this.build();
    gl.uniformMatrix4fv(loc.mvp, false, cam.m); gl.uniform3fv(loc.eye, cam.eye);
    const pass = (data, mode, lit, bias) => {
      gl.bindBuffer(gl.ARRAY_BUFFER, this.buf); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.DYNAMIC_DRAW);
      gl.enableVertexAttribArray(loc.pos); gl.vertexAttribPointer(loc.pos, 3, gl.FLOAT, false, 28, 0);
      gl.enableVertexAttribArray(loc.col); gl.vertexAttribPointer(loc.col, 4, gl.FLOAT, false, 28, 12);
      gl.uniform1f(loc.lit, lit); gl.uniform1f(loc.bias, bias); gl.drawArrays(mode, 0, data.length / 7);
    };
    if (cam.eye[1] > this.ground) { gl.depthMask(false); pass(shade, gl.TRIANGLES, 0, 0); gl.depthMask(true); }
    pass(solid, gl.TRIANGLES, 1, 0);
    pass(lines, gl.LINES, 0, 0.0004);
  }

  // The piece under the pointer, or -1.
  pick(e) {
    if (!this.layout || !this.world) return -1;
    const b = this.canvas.getBoundingClientRect(), k = this.camera();
    const px = (e.clientX - b.left) / b.width * 2 - 1, py = 1 - (e.clientY - b.top) / b.height * 2;
    const d = V.sub(V.add(V.mul(k.x, px * k.tan * k.w), V.mul(k.y, (py + k.shift) * k.tan)), k.z);
    let best = Infinity, piece = -1;
    this.world.forEach((p, f) => {
      for (const t of this.tris[f]) {
        const [a, u, v] = [p[t[0]], V.sub(p[t[1]], p[t[0]]), V.sub(p[t[2]], p[t[0]])];
        const h = V.cross(d, v), det = V.dot(u, h);
        if (Math.abs(det) < 1e-9) continue;
        const s = V.sub(k.eye, a), i = V.dot(s, h) / det, g = V.cross(s, u), j = V.dot(d, g) / det, z = V.dot(v, g) / det;
        if (i >= 0 && j >= 0 && i + j <= 1 && z > 0 && z < best) { best = z; piece = this.layout.faces[f].piece; }
      }
    });
    return piece;
  }
}

// Ear clipping, for the few faces that are not triangles.
function triangles(p) {
  const n = p.length, idx = [...p.keys()], out = [];
  let area = 0;
  for (let i = 0; i < n; i++) area += p[i][0] * p[(i + 1) % n][1] - p[i][1] * p[(i + 1) % n][0];
  const s = Math.sign(area), cr = (a, b, c) => s * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]));
  while (idx.length > 3) {
    const m = idx.length;
    let k = -1, most = -1;
    for (let i = 0; i < m; i++) {
      const [a, b, c] = [idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]].map(j => p[j]), q = cr(a, b, c);
      if (q > most && !idx.some(j => { const x = p[j]; return x !== a && x !== b && x !== c && cr(a, b, x) >= 0 && cr(b, c, x) >= 0 && cr(c, a, x) >= 0; })) { most = q; k = i; }
    }
    if (k < 0) k = 0;
    out.push([idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]]); idx.splice(k, 1);
  }
  out.push([...idx]);
  return out;
}
