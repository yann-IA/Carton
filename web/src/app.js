const $ = id => document.getElementById(id);
const esc = s => String(s).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const nf = (x, d = 0) => x.toLocaleString('fr-FR', { maximumFractionDigits: d });
const many = (n, one, more = one + 's') => `${nf(n)} ${n > 1 ? more : one}`;

// ---------------------------------------------------------------- engine (WebAssembly, in a worker)

const engineSource = `
  let api;
  const boot = bytes => WebAssembly.instantiate(bytes, {}).then(r => { api = r.instance.exports; });
  const call = req => {
    const data = new TextEncoder().encode(req), p = api.alloc(data.length);
    new Uint8Array(api.memory.buffer, p, data.length).set(data);
    const r = BigInt.asUintN(64, api.call(p, data.length)); api.free(p, data.length);
    const at = Number(r >> 32n), n = Number(r & 0xffffffffn);
    const out = new TextDecoder().decode(new Uint8Array(api.memory.buffer, at, n)); api.free(at, n);
    return out;
  };`;
const wasmBytes = () => Uint8Array.from(atob($('engine-wasm').textContent.trim()), c => c.charCodeAt(0));

const engine = (() => {
  let worker, ready, id = 0;
  const waiting = new Map();
  const start = () => {
    const src = engineSource + 'onmessage = async e => { try { if (e.data.boot) { await boot(e.data.boot); postMessage({ id: 0 }); } else postMessage({ id: e.data.id, out: call(e.data.req) }); } catch (x) { postMessage({ id: e.data.id || 0, fail: String(x) }); } }';
    ready = new Promise((ok, no) => {
      worker = new Worker(URL.createObjectURL(new Blob([src], { type: 'text/javascript' })));
      worker.onerror = no;
      worker.onmessage = e => {
        if (e.data.id === 0) return e.data.fail ? no(e.data.fail) : ok();
        const w = waiting.get(e.data.id);
        waiting.delete(e.data.id);
        // A crash leaves the engine unusable: start a new one.
        if (e.data.fail) { worker.terminate(); start(); w.no({ code: 'crash' }); } else w.ok(e.data.out);
      };
      worker.postMessage({ boot: wasmBytes() });
    }).catch(async () => {
      // No workers here (some sandboxes): run in the page.
      const local = new Function(engineSource + 'return { boot, call };')();
      await local.boot(wasmBytes());
      worker = null;
      engine.local = local.call;
    });
  };
  start();
  return {
    async call(req) {
      await ready;
      const text = JSON.stringify(req);
      const out = JSON.parse(worker ? await new Promise((ok, no) => { waiting.set(++id, { ok, no }); worker.postMessage({ id, req: text }); }) : engine.local(text));
      if (out.error) throw out.error;
      return out;
    },
  };
})();

const PROBLEMS = {
  empty: 'Ce modèle est vide.', bad_file: 'Ce fichier est abîmé ou utilise une variante que je ne sais pas lire.',
  bad_format: 'Format non pris en charge. Utilise un fichier OBJ, STL ou GLB.', too_many_faces: 'Trop de faces pour un patron : baisse le niveau de détail ou la taille.',
  bad_options: 'Ces dimensions ne vont pas ensemble : la feuille est trop petite pour les marges et les languettes.', crash: 'Le moteur a planté sur ce modèle. Essaie avec moins de détail.',
};
const problem = e => toast(PROBLEMS[e && e.code] || 'Quelque chose a échoué : ' + (e && e.message || e));
let toastTimer;
function toast(text) {
  $('toast').textContent = text; $('toast').classList.add('on');
  clearTimeout(toastTimer); toastTimer = setTimeout(() => $('toast').classList.remove('on'), 4200);
}

// ---------------------------------------------------------------- state

const PAPERS = [
  ['a4', 'A4', 210, 297], ['a4l', 'A4 paysage', 297, 210], ['a3', 'A3', 297, 420], ['a3l', 'A3 paysage', 420, 297], ['a2', 'A2', 420, 594], ['letter', 'Letter', 215.9, 279.4],
  ['l1', 'Laser 300 × 200', 300, 200], ['l2', 'Laser 400 × 400', 400, 400], ['l3', 'Laser 600 × 400', 600, 400], ['l4', 'Laser 900 × 600', 900, 600], ['l5', 'Laser 1300 × 900', 1300, 900], ['custom', 'Autres dimensions'],
];
const NUMBERS = ['size', 'page_w', 'page_h', 'margin', 'gap', 'tab_depth'];
const S = { name: '', source: null, total: 0, target: 0, mesh: null, layout: null, edited: false, past: [], future: [], sample: '' };
const view = new View3D($('view'));
const radio = name => document.querySelector(`input[name=${name}]:checked`).value;
const tinted = () => radio('paint') === 'yes';
const options = () => ({ ...Object.fromEntries(NUMBERS.map(k => [k, $(k).valueAsNumber])), tabs: radio('tabs'), inside: $('inside').checked });

const KEEP = 'cardboard-maker';
function remember() {
  try { localStorage.setItem(KEEP, JSON.stringify({ ...options(), paper: $('paper').value, paint: radio('paint'), format: radio('format'), style: radio('style'), numbers: $('numbers').checked, provider: $('ai-provider').value, model: $('ai-model').value || undefined, url: $('ai-url').value })); } catch { /* private window */ }
}
function recall() {
  let k = {};
  try { k = JSON.parse(localStorage.getItem(KEEP)) || {}; } catch { /* private window */ }
  for (const n of NUMBERS) if (Number.isFinite(k[n])) $(n).value = k[n];
  for (const n of ['inside', 'numbers']) if (typeof k[n] === 'boolean') $(n).checked = k[n];
  for (const n of ['tabs', 'format', 'style', 'paint']) for (const i of document.getElementsByName(n)) if (i.value === k[n]) i.checked = true;
  if (PAPERS.some(p => p[0] === k.paper)) $('paper').value = k.paper;
  return k;
}

// ---------------------------------------------------------------- pipeline

let job = 0;
async function busy(f) {
  const me = ++job;
  $('box').classList.add('busy');
  try { return await f(() => me === job); } catch (e) { if (me === job) problem(e); } finally { if (me === job) $('box').classList.remove('busy'); }
}

const COMFORT = 400;
async function load(name, mesh, sample = '', live = false) {
  // Heavy models start at a size one can glue; the slider gives more.
  const total = mesh.faces.reduce((n, f) => n + f.v.length - 2, 0);
  Object.assign(S, { name, source: mesh, total, target: total > COMFORT ? 300 : total, sample });
  if (!live) view.zoom = 1;
  $('name').textContent = name;
  $('name').style.setProperty('--len', Math.min(24, Math.max(...name.split(/[\s-]+/).map(w => w.length))));
  document.querySelectorAll('#samples button').forEach(b => b.setAttribute('aria-pressed', b.dataset.k === sample));
  detail(true);
  await reduce();
  $('fold').value = 1000; view.fold = 1; view.draw();
}

const LEAST = 12;
const most = () => Math.min(S.total, 3000);
function detail(set) {
  const least = Math.min(LEAST, S.total), span = Math.log(most() / least) || 1;
  if (set) $('detail').value = Math.log(S.target / least) / span * 100;
  else S.target = Math.round(least * Math.exp($('detail').value / 100 * span));
  $('detail-out').textContent = many(S.target, 'triangle');
  $('detail-hint').textContent = S.total > S.target ? `Le modèle d’origine en a ${nf(S.total)}. Moins il y en a, plus le collage est rapide.` : 'Tel que modélisé. Moins il y en a, plus le collage est rapide.';
}

const reduce = () => busy(async current => {
  const { mesh } = await engine.call({ op: 'prepare', mesh: S.source, max_faces: S.target });
  if (!current()) return;
  S.mesh = mesh;
  await unfold(current, null);
  S.edited = false; S.past = []; S.future = []; history();
});

async function unfold(current, folds) {
  const { layout } = await engine.call({ op: 'unfold', mesh: S.mesh, options: options(), folds });
  if (current()) show(layout);
  return layout;
}

function relayout(keep) {
  const o = options();
  if (NUMBERS.some(k => !Number.isFinite(o[k])) || !S.mesh) return;
  remember();
  return busy(async current => {
    await unfold(current, keep && S.layout ? S.layout.folds : null);
    if (keep || !current()) return;
    if (S.edited) toast('Dimensions changées : le découpage est reparti de zéro.');
    S.edited = false; S.past = []; S.future = []; history();
  });
}

// ---------------------------------------------------------------- cutting and joining by hand

const same = (a, b) => a[0] === b[0] && a[1] === b[1];
function edit(line) {
  const { layout } = S, joining = line.kind === 'cut';
  const folds = joining ? [...layout.folds, line.v] : layout.folds.filter(f => !same(f, line.v));
  return busy(async current => {
    const { layout: next } = await engine.call({ op: 'unfold', mesh: S.mesh, options: options(), folds });
    if (!current()) return;
    if (joining && next.stats.pieces !== layout.stats.pieces - 1)
      return toast(line.mate === line.piece ? 'Ces deux bords sont déjà sur la même pièce.' : 'Impossible de recoller ici : ça se chevauche ou ça dépasse de la feuille.');
    S.past.push(layout); S.future = []; S.edited = true;
    show(next); history();
    if (!joining) toast(next.stats.pieces > layout.stats.pieces ? 'Pièce séparée en deux.' : 'Pli coupé.');
  });
}
function travel(from, to) {
  if (!from.length) return;
  job++; $('box').classList.remove('busy');
  to.push(S.layout); show(from.pop()); history();
}
function history() { $('undo').disabled = !S.past.length; $('redo').disabled = !S.future.length; }

// ---------------------------------------------------------------- the sheets

const cam = { x: 0, y: 0, k: 1, auto: true };
const GAP = 16;
let spots = [];

function show(layout) {
  const first = !S.layout || S.layout.stats.sheets !== layout.stats.sheets || S.layout.options.page_w !== layout.options.page_w || S.layout.options.page_h !== layout.options.page_h;
  S.layout = layout;
  const { stats: s, options: o } = layout;
  $('dims').textContent = layout.size.map(x => nf(x / 10, 1)).join(' × ') + ' cm';
  $('count').textContent = `${many(s.pieces, 'pièce')}, ${many(s.sheets, 'feuille')}`;
  $('ship-name').textContent = S.name;
  $('ship-what').textContent = `${many(s.pieces, 'pièce')} sur ${many(s.sheets, 'feuille')}, ${many(s.seams, 'couture')} à coller, ${nf(s.cut_length / 1000, 1)} m de découpe.`;
  view.colors = tinted();
  view.set(layout, i => i * (o.page_w + GAP));
  drawSheets();
  if (first || cam.auto) fit();
  idleTip();
}

const P = p => `${p[0].toFixed(2)} ${p[1].toFixed(2)}`;
const poly = pts => 'M' + pts.map(P).join('L') + 'Z';

function drawSheets() {
  const l = S.layout, { page_w: W, page_h: H } = l.options, n = l.stats.sheets, box = $('mat').getBoundingClientRect();
  // As many columns as make the sheets largest.
  let cols = 1, best = 0;
  for (let c = 1; c <= n; c++) {
    const k = Math.min((box.width - 70) / (c * (W + GAP)), (box.height - 130) / (Math.ceil(n / c) * (H + GAP)));
    if (k > best) { best = k; cols = c; }
  }
  spots = Array.from({ length: n }, (_, i) => [(i % cols) * (W + GAP), Math.floor(i / cols) * (H + GAP)]);
  const colors = tinted();
  $('sheets').classList.toggle('blank', !colors);
  const dark = f => { const c = colors && f !== undefined && l.mesh.faces[f].c; return c && 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2] <= 90 ? ' light' : ''; };
  const text = (cls, t) => `<text class="${cls}${dark(t.face)}" transform="translate(${t.at[0].toFixed(2)} ${t.at[1].toFixed(2)}) scale(1 -1) rotate(${(-t.rot * 180 / Math.PI).toFixed(1)}) scale(${(t.size * 1.35).toFixed(2)})">${esc(t.s)}</text>`;
  const out = [`<defs><pattern id="g1" width="10" height="10" patternUnits="userSpaceOnUse"><path d="M10 0H0V10" fill="none" stroke="var(--mat-line)" stroke-width=".25"/></pattern><pattern id="g2" width="50" height="50" patternUnits="userSpaceOnUse"><path d="M50 0H0V50" fill="none" stroke="var(--mat-line)" stroke-width=".8"/></pattern></defs><g id="world"><rect x="-4000" y="-4000" width="12000" height="12000" fill="url(#g1)"/><rect x="-4000" y="-4000" width="12000" height="12000" fill="url(#g2)"/>`];
  const by = (list, sheet) => sheet.map(() => []);
  const lines = by(0, spots), tabs = by(0, spots);
  l.lines.forEach((x, i) => lines[l.pieces[x.piece].sheet].push([x, i]));
  l.tabs.forEach(t => tabs[l.pieces[t.piece].sheet].push(t));
  spots.forEach(([x, y], i) => {
    out.push(`<text class="sheet-n" x="${x}" y="${y}" dy="-.4em">${n > 1 ? `Feuille ${i + 1}` : ''}</text><rect class="drop" x="${x + 2.5}" y="${y + 3}" width="${W}" height="${H}"/><rect class="sheet" x="${x}" y="${y}" width="${W}" height="${H}"/><g transform="translate(${x} ${y + H}) scale(1 -1)">`);
    for (const t of tabs[i]) out.push(`<path class="tab" d="${poly(t.poly)}"/>`);
    l.pieces.forEach((p, k) => {
      if (p.sheet !== i) return;
      out.push(`<g class="piece" data-p="${k}">` + p.faces.map(f => {
        const c = colors && l.mesh.faces[f].c, st = c ? ` style="fill:rgb(${c})"` : '';
        return `<path class="face"${st} d="${poly(l.faces[f].pts)}"/>`;
      }).join('') + '</g>');
    });
    const seg = (cls, a, b, more = '') => `<path class="${cls}" d="M${P(a)}L${P(b)}"${more}/>`;
    for (const [e] of lines[i]) if (e.kind === 'mountain' || e.kind === 'valley') out.push(seg(e.kind + dark(e.face), ...e.seg));
    for (const t of tabs[i]) out.push(seg(t.fold === 'flat' ? 'mountain' : t.fold, t.poly[0], t.poly[3]));
    l.pieces.forEach(p => { if (p.sheet === i) out.push(`<path class="outline" d="${p.outline.map(poly).join('')}"/>`, text('pname', p.label)); });
    l.texts.forEach((t, k) => { if (l.text_sheets[k] === i) out.push(text('num', t)); });
    for (const [e, k] of lines[i]) if (e.kind !== 'cut' || e.mate !== undefined) out.push(seg('hit', ...e.seg, ` data-e="${k}"`));
    out.push('</g>');
  });
  out.push('<g id="marks"></g></g>');
  $('sheets').innerHTML = out.join('');
  aim();
}

function aim() { const w = $('world'); if (w) w.setAttribute('transform', `translate(${cam.x} ${cam.y}) scale(${cam.k})`); $('sheets').style.setProperty('--k', cam.k); }
function fit() {
  if (!S.layout) return;
  const b = $('mat').getBoundingClientRect(), { page_w: W, page_h: H } = S.layout.options, small = b.width < 500 || b.height < 460;
  const [l, r, t, m] = small ? [18, 14, 78, 58] : [44, 28, 96, 64];
  const w = Math.max(...spots.map(s => s[0])) + W, h = Math.max(...spots.map(s => s[1])) + H;
  cam.k = Math.min((b.width - l - r) / w, (b.height - t - m) / h);
  cam.x = l + (b.width - l - r - w * cam.k) / 2; cam.y = t + (b.height - t - m - h * cam.k) / 2; cam.auto = true;
  aim();
}
function zoom(f, x, y) {
  f = Math.max(0.05, Math.min(40, cam.k * f)) / cam.k;
  cam.x = x - (x - cam.x) * f; cam.y = y - (y - cam.y) * f; cam.k *= f; cam.auto = false;
  aim();
}

const idleTip = () => {
  const s = S.layout.stats, notes = [];
  if (s.open_edges) notes.push(`${many(s.open_edges, 'bord')} ouvert${s.open_edges > 1 ? 's' : ''} : ce modèle n’est pas fermé.`);
  if (s.missing_tabs && radio('tabs') !== 'none') notes.push(`${many(s.missing_tabs, 'petite arête', 'petites arêtes')} sans languette, à coller bord à bord.`);
  if (s.shells > 1) notes.push(`${nf(s.shells)} éléments séparés à assembler.`);
  $('tip').textContent = 'Clique sur un pli pour couper, sur un bord pour recoller. ' + notes.join(' ');
};

const toMat = (e, i) => { const s = spots[S.layout.pieces[e.piece].sheet], H = S.layout.options.page_h; return e.seg.map(p => [s[0] + p[0], s[1] + H - p[1]]); };
function hover(k) {
  const l = S.layout, marks = $('marks');
  if (!marks) return;
  if (k < 0) { marks.innerHTML = ''; idleTip(); return; }
  const e = l.lines[k], a = toMat(e), line = (c, s) => `<path class="hot ${c}" d="M${P(s[0])}L${P(s[1])}"/>`;
  if (e.kind !== 'cut') { marks.innerHTML = line('f', a); $('tip').textContent = 'Couper ce pli.'; return; }
  const o = l.lines.find((x, i) => i !== k && x.num === e.num && x.num !== undefined);
  let s = line('s', a);
  if (o) {
    const b = toMat(o), mid = q => [(q[0][0] + q[1][0]) / 2, (q[0][1] + q[1][1]) / 2], [m, n] = [mid(a), mid(b)];
    const bow = Math.hypot(m[0] - n[0], m[1] - n[1]) * 0.25;
    s += line('s', b) + `<path class="link" d="M${P(m)}Q${P([(m[0] + n[0]) / 2, (m[1] + n[1]) / 2 - bow])} ${P(n)}"/>`;
  }
  marks.innerHTML = s;
  const names = [e.piece, e.mate].map(i => l.pieces[i].label.s);
  $('tip').textContent = e.mate === e.piece ? `Couture ${e.num}, sur la pièce ${names[0]}.` : `Couture ${e.num}, entre ${names[0]} et ${names[1]}. Clique pour les recoller à plat.`;
}
function light(piece) {
  if (view.lit === piece) return;
  view.lit = piece; view.draw();
  document.querySelectorAll('.piece').forEach(g => {
    const on = +g.dataset.p === piece;
    if (g.classList.toggle('lit', on) !== on || on || g.dataset.on) {
      g.dataset.on = on ? 1 : '';
      for (const f of g.children) { if (on) { f.dataset.c = f.style.fill; f.style.fill = '#ffd23f'; } else if (f.dataset.c !== undefined) f.style.fill = f.dataset.c; }
    }
  });
}
view.onhover = light;

{
  const svg = $('sheets'), at = new Map();
  let moved = 0, gap = 0, down = -1;
  const local = e => { const b = svg.getBoundingClientRect(); return [e.clientX - b.left, e.clientY - b.top]; };
  const lineOf = e => e.target.dataset && e.target.dataset.e !== undefined ? +e.target.dataset.e : -1;
  svg.addEventListener('pointerdown', e => { at.set(e.pointerId, local(e)); moved = 0; down = lineOf(e); });
  svg.addEventListener('pointermove', e => {
    const p = at.get(e.pointerId), q = local(e);
    if (!p) {
      hover(lineOf(e));
      const g = e.target.closest && e.target.closest('.piece'), k = lineOf(e);
      return light(k >= 0 ? S.layout.lines[k].piece : g ? +g.dataset.p : -1);
    }
    moved += Math.hypot(q[0] - p[0], q[1] - p[1]);
    if (moved > 5 && !svg.classList.contains('drag')) { svg.classList.add('drag'); svg.setPointerCapture(e.pointerId); }
    if (at.size === 1 && moved > 5) { cam.x += q[0] - p[0]; cam.y += q[1] - p[1]; cam.auto = false; aim(); }
    at.set(e.pointerId, q);
    if (at.size === 2) {
      const [a, b] = [...at.values()], d = Math.hypot(a[0] - b[0], a[1] - b[1]);
      if (gap) zoom(d / gap, (a[0] + b[0]) / 2, (a[1] + b[1]) / 2);
      gap = d;
    }
  });
  const up = e => {
    const was = at.delete(e.pointerId); gap = 0; svg.classList.remove('drag');
    if (was && e.type === 'pointerup' && moved <= 5 && down >= 0) { const line = S.layout.lines[down]; hover(-1); edit(line); }
    down = -1;
  };
  svg.addEventListener('pointerup', up); svg.addEventListener('pointercancel', up);
  svg.addEventListener('pointerleave', () => { hover(-1); light(-1); });
  svg.addEventListener('wheel', e => { e.preventDefault(); zoom(Math.exp(-e.deltaY * 0.0014), ...local(e)); }, { passive: false });
  new ResizeObserver(() => { if (S.layout && cam.auto) { drawSheets(); fit(); } }).observe($('mat'));
}

// ---------------------------------------------------------------- controls

const STEPS = [...document.querySelectorAll('#steps button')];
function step(n) {
  const open = n && !(STEPS[n - 1].getAttribute('aria-expanded') === 'true');
  $('box').classList.toggle('shut', !open);
  STEPS.forEach((b, i) => b.setAttribute('aria-expanded', open && i === n - 1));
  if (open) document.querySelectorAll('#flap section').forEach(s => { s.hidden = +s.dataset.step !== n; });
  if (open) $('flap').scrollTop = 0;
}
STEPS.forEach((b, i) => b.addEventListener('click', () => step(i + 1)));

$('fold').addEventListener('input', () => { view.fold = $('fold').value / 1000; view.draw(); });
$('undo').addEventListener('click', () => travel(S.past, S.future));
$('redo').addEventListener('click', () => travel(S.future, S.past));
$('fit').addEventListener('click', () => { cam.auto = true; drawSheets(); fit(); });
addEventListener('keydown', e => {
  if (/INPUT|TEXTAREA|SELECT/.test(e.target.tagName) && e.target.type !== 'range') return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); e.shiftKey ? travel(S.future, S.past) : travel(S.past, S.future); }
  if (e.key === '0') $('fit').click();
});

let later;
const soon = f => { clearTimeout(later); later = setTimeout(f, 220); };
$('detail').addEventListener('input', () => { detail(false); soon(reduce); });
for (const k of NUMBERS) $(k).addEventListener('input', () => soon(() => relayout(k === 'gap')));
for (const i of document.getElementsByName('tabs')) i.addEventListener('change', () => relayout(false));
$('inside').addEventListener('change', () => relayout(true));
for (const i of document.getElementsByName('paint')) i.addEventListener('change', () => { remember(); view.colors = tinted(); view.draw(); drawSheets(); format(); });
$('again').addEventListener('click', () => { S.edited = false; relayout(false); });
$('paper').innerHTML = PAPERS.map(p => `<option value="${p[0]}">${p[1]}</option>`).join('');
const paper = () => { $('custom').hidden = $('paper').value !== 'custom'; };
$('paper').addEventListener('change', () => {
  const p = PAPERS.find(x => x[0] === $('paper').value);
  if (p[2]) { $('page_w').value = p[2]; $('page_h').value = p[3]; }
  paper(); relayout(false);
});

$('open').addEventListener('click', () => $('file').click());
$('file').addEventListener('change', () => { if ($('file').files[0]) open($('file').files[0]); $('file').value = ''; });
const base64 = async blob => new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result.slice(r.result.indexOf(',') + 1)); r.onerror = no; r.readAsDataURL(blob); });
async function open(file) {
  if (file.size > 60e6) return toast('Fichier trop lourd : 60 Mo au plus.');
  toast('Lecture de ' + file.name);
  const mesh = await busy(async () => (await engine.call({ op: 'import', name: file.name, data: await base64(file) })).mesh);
  if (mesh) { $('toast').classList.remove('on'); await load(file.name.replace(/\.[^.]+$/, ''), mesh); }
}
let inside = 0;
addEventListener('dragenter', e => { e.preventDefault(); inside++; $('box').classList.add('over'); });
addEventListener('dragleave', () => { if (--inside <= 0) { inside = 0; $('box').classList.remove('over'); } });
addEventListener('dragover', e => e.preventDefault());
addEventListener('drop', e => { e.preventDefault(); inside = 0; $('box').classList.remove('over'); if (e.dataTransfer.files[0]) open(e.dataTransfer.files[0]); });

// ---------------------------------------------------------------- export

const HINTS = {
  pdf: 'Toutes les feuilles dans un seul fichier. Imprime à 100 %, sans ajustement à la page.', svg: 'Un fichier par feuille, un calque par opération.', eps: 'Un fichier par feuille, pour Illustrator et les logiciels de découpe.',
  dxf: 'Un fichier par feuille, en millimètres : calques CUT, FOLD_MOUNTAIN, FOLD_VALLEY et NUMBERS.', stl: 'L’objet low poly fermé, en millimètres.', obj: 'L’objet low poly fermé, en millimètres.',
};
function format() {
  const f = radio('format'), flat = f !== 'stl' && f !== 'obj';
  $('machine').hidden = !flat || f === 'dxf'; $('paint').hidden = !flat || f === 'dxf' || radio('style') === 'laser'; $('numbers-field').hidden = !flat;
  $('format-hint').textContent = HINTS[f] + (flat && f !== 'dxf' && radio('style') === 'laser' ? ' Rouge : couper. Bleu : pli montagne. Vert : pli vallée. Noir : graver.' : '');
  $('save').textContent = 'Télécharger en ' + f.toUpperCase();
}
for (const n of ['format', 'style']) for (const i of document.getElementsByName(n)) i.addEventListener('change', () => { format(); remember(); });
$('numbers').addEventListener('change', remember);
$('save').addEventListener('click', () => busy(async () => {
  const f = await engine.call({ op: 'export', layout: S.layout, export: { format: radio('format'), style: radio('style'), colors: tinted(), numbers: $('numbers').checked, name: S.name } });
  if (!$('paint').hidden && !tinted()) f.name = f.name.replace(/(\.\w+)$/, '-a-colorier$1');
  const blob = new Blob([Uint8Array.from(atob(f.data), c => c.charCodeAt(0))], { type: f.mime });
  // Published on claude.ai, the page hands files over instead of downloading them.
  if (window.claude && window.claude.use) {
    const downloads = await window.claude.use('downloads');
    if (!downloads) return toast('Téléchargement impossible ici. Ouvre le fichier cardboard-maker.html sur ton ordinateur.');
    try { await downloads.save({ filename: f.name, data: blob }); toast(f.name + ' est prêt.'); } catch { toast('Téléchargement annulé.'); }
    return;
  }
  const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(blob), download: f.name });
  document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 60e3);
  toast(f.name + ' est téléchargé.');
}));

// ---------------------------------------------------------------- start

const samples = JSON.parse($('samples-data').textContent);
$('samples').innerHTML = Object.keys(samples).map(k => `<button type="button" data-k="${k}"><canvas></canvas>${samples[k].name}</button>`).join('');
document.querySelectorAll('#samples button').forEach(b => {
  const s = samples[b.dataset.k];
  thumb(b.firstChild, s.mesh);
  b.addEventListener('click', () => load(s.name, s.mesh, b.dataset.k));
});
function thumb(c, m) {
  c.width = c.height = 160;
  const g = c.getContext('2d'), [cy, sy, cp, sp] = [Math.cos(0.75), Math.sin(0.75), Math.cos(0.4), Math.sin(0.4)];
  const p = m.verts.map(([x, y, z]) => { const u = x * cy - z * sy, w = x * sy + z * cy; return [u, y * cp - w * sp, y * sp + w * cp]; });
  const [xs, ys] = [0, 1].map(k => p.map(v => v[k])), mid = a => (Math.min(...a) + Math.max(...a)) / 2;
  const k = 136 / Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)), [mx, my] = [mid(xs), mid(ys)];
  m.faces.map(f => ({ f, q: f.v.map(i => p[i]) })).sort((a, b) => a.q.reduce((s, v) => s + v[2], 0) / a.q.length - b.q.reduce((s, v) => s + v[2], 0) / b.q.length).forEach(({ f, q }) => {
    const n = V.norm(q.reduce((s, v, i) => V.add(s, V.cross(v, q[(i + 1) % q.length])), [0, 0, 0]));
    if (n[2] <= 0) return;
    const l = 0.55 + 0.5 * Math.max(0, V.dot(n, V.norm([-0.45, 0.8, 0.6])));
    g.fillStyle = g.strokeStyle = `rgb(${f.c.map(x => Math.min(255, x * l))})`;
    g.beginPath(); q.forEach(v => g.lineTo(80 + (v[0] - mx) * k, 80 - (v[1] - my) * k)); g.closePath(); g.fill(); g.stroke();
  });
}

// ---------------------------------------------------------------- the AI (in the application only)

const AI_ERRORS = {
  no_key: 'Entre ta clé API.', key: 'Clé refusée par le fournisseur.', credit: 'Plus de crédit chez ce fournisseur.', limit: 'Trop de demandes ou quota atteint : réessaie plus tard.',
  busy: 'Le fournisseur est débordé, réessaie dans un moment.', network: 'Pas de réponse : vérifie la connexion et l’adresse du serveur.', timeout: 'Le fournisseur a mis trop longtemps à répondre.',
  url: 'L’adresse doit commencer par http:// ou https://.', missing: 'Modèle ou adresse introuvable.', refused: 'Demande refusée.', refusal: 'L’IA a refusé cette demande.',
  length: 'Réponse trop longue pour ce modèle.', turns: 'L’IA n’a pas fini à temps. Le résultat est utilisable, ou demande une retouche.', nothing: 'L’IA n’a rien modélisé.',
  answer: 'Réponse incompréhensible du serveur.', already: 'Une création est déjà en cours.', stopped: 'Arrêté.', provider: 'Fournisseur inconnu.',
};
const DOING = [
  [/^guide|^describe|^get_|^select|^face_frame/, 'Étudie'], [/^create_object/, 'Commence l’objet'], [/^create_|^extrude_outline|^lathe|^sweep|^place/, 'Ajoute un volume'], [/^paint|^set_group/, 'Met en couleur'],
  [/^render/, 'Regarde le résultat'], [/^validate|^unfold/, 'Vérifie le pliage'], [/^undo|^rollback|^checkpoint/, 'Revient en arrière'], [/^batch/, 'Enchaîne plusieurs étapes'], [/./, 'Façonne'],
];
const doing = (name, node) => DOING.find(d => d[0].test(name))[1] + (node ? ` : ${node.replace(/_/g, ' ')}` : '');

function assistant(kept) {
  if (!window.APP) { $('ai').hidden = true; return; }
  $('ai-off').hidden = true;
  let settings, running, listed = '';
  const log = (text, bad) => { $('ai-log').insertAdjacentHTML('beforeend', `<li${bad ? ' class="bad"' : ''}>${esc(text)}</li>`); $('ai-log').scrollTop = 1e6; };
  const failed = e => log((AI_ERRORS[e.code] || 'Erreur.') + (e.detail ? ` (${e.detail})` : ''), true);
  const ask = more => JSON.stringify({ provider: $('ai-provider').value, url: $('ai-url').value, key: $('ai-key').value, remember: $('ai-remember').checked, ...more });
  const post = (path, more, signal) => fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: ask(more), signal });
  const custom = () => $('ai-provider').value === 'custom';
  const has = () => custom() ? settings.kept_urls.includes($('ai-url').value.trim().replace(/\/+$/, '')) : settings.providers.find(p => p.id === $('ai-provider').value).kept;
  const fill = (list, pick) => {
    $('ai-model').innerHTML = list.map(m => `<option value="${esc(m.id)}">${esc(m.name)}</option>`).join('') || '<option value="">Clé d’abord</option>';
    if (list.some(m => m.id === pick)) $('ai-model').value = pick;
  };
  async function models(pick) {
    const now = ask();
    if (now === listed) return;
    listed = now; fill([]);
    if (custom() ? !$('ai-url').value : !$('ai-key').value && !has()) return;
    $('ai-model').innerHTML = '<option value="">Chargement</option>';
    const r = await post('api/models').then(x => x.json()).catch(() => ({ code: 'network' }));
    if (listed !== now) return;
    $('ai-log').textContent = '';
    if (r.models) fill(r.models, pick); else { fill([]); listed = ''; failed(r); }
    remember();
  }
  const provider = pick => {
    $('ai-url-field').hidden = !custom(); $('ai-key').value = '';
    $('ai-key').placeholder = has() ? 'Gardée sur cet ordinateur' : custom() ? 'Facultative' : ''; $('ai-remember').checked = has();
    return models(pick);
  };
  fetch('api/settings').then(r => r.json()).then(s => {
    settings = s;
    $('ai-provider').innerHTML = s.providers.map(p => `<option value="${p.id}">${esc(p.name || 'Autre serveur (Ollama…)')}</option>`).join('');
    if (s.providers.some(p => p.id === kept.provider)) $('ai-provider').value = kept.provider;
    $('ai-url').value = kept.url || '';
    provider(kept.model);
  });
  $('ai-provider').addEventListener('change', () => provider());
  for (const i of ['ai-key', 'ai-url']) $(i).addEventListener('change', () => models($('ai-model').value));
  $('ai-model').addEventListener('change', remember);

  $('ai-go').addEventListener('click', async () => {
    if (running) return running.abort();
    const prompt = $('ai-prompt').value.trim();
    if (!prompt) return $('ai-prompt').focus();
    if (!$('ai-model').value) { listed = ''; await models(); if (!$('ai-model').value) return $('ai-key').focus(); }
    running = new AbortController();
    $('ai-log').textContent = ''; $('ai-go').textContent = 'Arrêter';
    log('Réfléchit à la forme');
    let latest, showing;
    const draw = async () => { if (showing) return; showing = true; while (latest) { const m = latest; latest = null; await load(m.name, m.mesh, '', true); } showing = false; };
    const on = e => {
      if (e.type === 'tool') log(doing(e.name, e.node));
      else if (e.type === 'text') log(e.text);
      else if (e.type === 'mesh') { latest = e; $('ai-retouch-field').hidden = false; draw(); }
      else if (e.type === 'done') log(`Terminé. ${nf(e.input)} jetons lus, ${nf(e.output)} écrits.`);
      else if (e.type === 'error') failed(e);
    };
    try {
      const r = await post('api/generate', { model: $('ai-model').value, prompt, retouch: !$('ai-retouch-field').hidden && $('ai-retouch').checked }, running.signal);
      const reader = r.body.pipeThrough(new TextDecoderStream()).getReader();
      for (let rest = ''; ;) {
        const { value, done } = await reader.read();
        if (done) break;
        const lines = (rest + value).split('\n'); rest = lines.pop();
        for (const l of lines) on(JSON.parse(l));
      }
    } catch (e) { failed({ code: e.name === 'AbortError' ? 'stopped' : 'network' }); }
    running = null; $('ai-go').textContent = 'Modéliser';
  });
  // Tells the application that a page is open: it quits after the last one.
  new EventSource('api/alive');
}

const kept = recall();
paper(); format(); history();
assistant(kept);
if (innerWidth <= 960) step(1);
{
  const [k] = Object.keys(samples), object = new URLSearchParams(location.search).get('object');
  const first = () => load(samples[k].name, samples[k].mesh, k);
  // Served by forgeron-mcp: show the object being modeled.
  if (object && location.protocol.startsWith('http')) {
    fetch('api/paper.json?object=' + encodeURIComponent(object)).then(r => (r.ok ? r.json() : Promise.reject())).then(o => load(o.name, o.mesh)).catch(first);
  } else first();
}
