// Turning a photo of a page into a scan (SPEC.md §19.1): find the page,
// pull it square, and make the paper white. Plain arithmetic on pixels;
// nothing here knows about the screen, so it can be tested on its own.

/// The longest side of the picture a page is looked for in. Small, so it
/// is quick; the corners are scaled back up afterwards.
const LOOK_AT = 320;

function grey(data, n) {
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i++) out[i] = (data[4 * i] * 77 + data[4 * i + 1] * 150 + data[4 * i + 2] * 29) >> 8;
  return out;
}

/// The level that best splits light from dark (Otsu's method).
function split(levels, n) {
  const counts = new Uint32Array(256);
  for (let i = 0; i < n; i++) counts[levels[i]]++;
  let total = 0;
  for (let v = 0; v < 256; v++) total += v * counts[v];
  let below = 0;
  let sumBelow = 0;
  let best = 0;
  let at = 127;
  for (let v = 0; v < 256; v++) {
    below += counts[v];
    if (below === 0 || below === n) continue;
    sumBelow += v * counts[v];
    const gap = sumBelow / below - (total - sumBelow) / (n - below);
    const score = below * (n - below) * gap * gap;
    if (score > best) { best = score; at = v; }
  }
  return at;
}

/// Find a light page on a darker surface. Gives its four corners in the
/// picture's own measure, clockwise from the top left, or null when no
/// page stands out (then the person sets the corners by hand).
export function findPage(source, width, height) {
  const scale = Math.min(1, LOOK_AT / Math.max(width, height));
  const w = Math.max(8, Math.round(width * scale));
  const h = Math.max(8, Math.round(height * scale));
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  ctx.drawImage(source, 0, 0, w, h);
  const n = w * h;
  const levels = grey(ctx.getImageData(0, 0, w, h).data, n);
  const cut = split(levels, n);

  // The largest patch of light pixels that touch one another.
  const seen = new Uint8Array(n);
  const queue = new Int32Array(n);
  let best = null;
  for (let start = 0; start < n; start++) {
    if (seen[start] || levels[start] <= cut) continue;
    let head = 0;
    let tail = 0;
    queue[tail++] = start;
    seen[start] = 1;
    // The pixels furthest towards each corner of the picture.
    const far = { tl: start, tr: start, br: start, bl: start };
    const reach = { tl: Infinity, tr: -Infinity, br: -Infinity, bl: Infinity };
    while (head < tail) {
      const at = queue[head++];
      const x = at % w;
      const y = (at - x) / w;
      if (x + y < reach.tl) { reach.tl = x + y; far.tl = at; }
      if (x - y > reach.tr) { reach.tr = x - y; far.tr = at; }
      if (x + y > reach.br) { reach.br = x + y; far.br = at; }
      if (x - y < reach.bl) { reach.bl = x - y; far.bl = at; }
      for (const next of [x > 0 && at - 1, x < w - 1 && at + 1, y > 0 && at - w, y < h - 1 && at + w]) {
        if (next === false || seen[next] || levels[next] <= cut) continue;
        seen[next] = 1;
        queue[tail++] = next;
      }
    }
    if (!best || tail > best.size) best = { size: tail, far };
  }
  // Too small to be the page, or so large that it is the whole picture.
  if (!best || best.size < n * 0.08 || best.size > n * 0.95) return null;
  const point = (at) => ({ x: ((at % w) + 0.5) / scale, y: (Math.floor(at / w) + 0.5) / scale });
  const corners = [point(best.far.tl), point(best.far.tr), point(best.far.br), point(best.far.bl)];
  // Four corners that enclose next to nothing are not a page.
  const area = Math.abs(corners.reduce((sum, p, i) => {
    const q = corners[(i + 1) % 4];
    return sum + p.x * q.y - q.x * p.y;
  }, 0)) / 2;
  return area < width * height * 0.05 ? null : corners;
}

/// Solve a·x = b for eight unknowns, by elimination.
function solve(a, b) {
  const n = b.length;
  for (let col = 0; col < n; col++) {
    let pivot = col;
    for (let row = col + 1; row < n; row++) if (Math.abs(a[row][col]) > Math.abs(a[pivot][col])) pivot = row;
    if (Math.abs(a[pivot][col]) < 1e-9) return null;
    [a[col], a[pivot]] = [a[pivot], a[col]];
    [b[col], b[pivot]] = [b[pivot], b[col]];
    for (let row = col + 1; row < n; row++) {
      const by = a[row][col] / a[col][col];
      for (let k = col; k < n; k++) a[row][k] -= by * a[col][k];
      b[row] -= by * b[col];
    }
  }
  const x = new Array(n).fill(0);
  for (let row = n - 1; row >= 0; row--) {
    let sum = b[row];
    for (let k = row + 1; k < n; k++) sum -= a[row][k] * x[k];
    x[row] = sum / a[row][row];
  }
  return x;
}

const distance = (p, q) => Math.hypot(p.x - q.x, p.y - q.y);

/// Pull the part of a picture inside four corners (clockwise from the top
/// left) out square, as if the page had been photographed from straight
/// above. Gives a canvas no longer than `longest` on its longer side.
export function straighten(source, width, height, corners, longest) {
  const from = document.createElement('canvas');
  from.width = width;
  from.height = height;
  const fromCtx = from.getContext('2d', { willReadFrequently: true });
  fromCtx.drawImage(source, 0, 0, width, height);
  const src = fromCtx.getImageData(0, 0, width, height).data;

  const [tl, tr, br, bl] = corners;
  let w = Math.max(distance(tl, tr), distance(bl, br));
  let h = Math.max(distance(tl, bl), distance(tr, br));
  const scale = Math.min(1, longest / Math.max(w, h));
  w = Math.max(1, Math.round(w * scale));
  h = Math.max(1, Math.round(h * scale));

  // The mapping from the square result back to the picture: eight numbers
  // fixed by where the four corners go.
  const to = [{ x: 0, y: 0 }, { x: w, y: 0 }, { x: w, y: h }, { x: 0, y: h }];
  const a = [];
  const b = [];
  to.forEach((p, i) => {
    const q = corners[i];
    a.push([p.x, p.y, 1, 0, 0, 0, -p.x * q.x, -p.y * q.x]);
    b.push(q.x);
    a.push([0, 0, 0, p.x, p.y, 1, -p.x * q.y, -p.y * q.y]);
    b.push(q.y);
  });
  const m = solve(a, b);
  const out = document.createElement('canvas');
  out.width = w;
  out.height = h;
  const outCtx = out.getContext('2d');
  if (!m) {
    outCtx.drawImage(from, 0, 0, w, h);
    return out;
  }
  const image = outCtx.createImageData(w, h);
  const dst = image.data;
  const maxX = width - 1;
  const maxY = height - 1;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const px = x + 0.5;
      const py = y + 0.5;
      const depth = m[6] * px + m[7] * py + 1;
      let u = (m[0] * px + m[1] * py + m[2]) / depth - 0.5;
      let v = (m[3] * px + m[4] * py + m[5]) / depth - 0.5;
      u = u < 0 ? 0 : u > maxX ? maxX : u;
      v = v < 0 ? 0 : v > maxY ? maxY : v;
      // Between four pixels: a share of each.
      const x0 = Math.floor(u);
      const y0 = Math.floor(v);
      const x1 = x0 < maxX ? x0 + 1 : x0;
      const y1 = y0 < maxY ? y0 + 1 : y0;
      const fx = u - x0;
      const fy = v - y0;
      const i00 = 4 * (y0 * width + x0);
      const i10 = 4 * (y0 * width + x1);
      const i01 = 4 * (y1 * width + x0);
      const i11 = 4 * (y1 * width + x1);
      const o = 4 * (y * w + x);
      for (let c = 0; c < 3; c++) {
        const top = src[i00 + c] + (src[i10 + c] - src[i00 + c]) * fx;
        const bottom = src[i01 + c] + (src[i11 + c] - src[i01 + c]) * fx;
        dst[o + c] = top + (bottom - top) * fy;
      }
      dst[o + 3] = 255;
    }
  }
  outCtx.putImageData(image, 0, 0);
  return out;
}

/// The level below which a given share of the pixels fall.
function levelAt(counts, total, share) {
  let seen = 0;
  for (let v = 0; v < 256; v++) {
    seen += counts[v];
    if (seen >= total * share) return v;
  }
  return 255;
}

/// Make a straightened page easier to read, in place.
/// `colour`: left as taken. `clear`: the paper is made white and the ink
/// dark, keeping colour. `grey`: the same, without colour.
export function clean(canvas, how) {
  if (how === 'colour') return canvas;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  const image = ctx.getImageData(0, 0, canvas.width, canvas.height);
  const data = image.data;
  const n = canvas.width * canvas.height;
  const levels = grey(data, n);
  const counts = new Uint32Array(256);
  for (let i = 0; i < n; i++) counts[levels[i]]++;
  // Most of a page is paper: what is lighter than three quarters of it is
  // taken for white, and the darkest fiftieth for black.
  const black = levelAt(counts, n, 0.02);
  const white = Math.max(black + 16, levelAt(counts, n, 0.75));
  const span = white - black;
  if (how === 'grey') {
    for (let i = 0; i < n; i++) {
      const v = ((levels[i] - black) * 255) / span;
      data[4 * i] = data[4 * i + 1] = data[4 * i + 2] = v;
    }
  } else {
    // Each colour is stretched to its own white, so that paper lit by a
    // warm lamp comes out white and not cream.
    for (let c = 0; c < 3; c++) {
      const of = new Uint32Array(256);
      for (let i = 0; i < n; i++) of[data[4 * i + c]]++;
      const top = Math.max(black + 16, levelAt(of, n, 0.75));
      for (let i = 0; i < n; i++) data[4 * i + c] = ((data[4 * i + c] - black) * 255) / (top - black);
    }
  }
  ctx.putImageData(image, 0, 0);
  return canvas;
}

/// A picture turned a quarter turn clockwise, as a canvas.
export function turn(source, width, height) {
  const out = document.createElement('canvas');
  out.width = height;
  out.height = width;
  const ctx = out.getContext('2d');
  ctx.translate(height, 0);
  ctx.rotate(Math.PI / 2);
  ctx.drawImage(source, 0, 0, width, height);
  return out;
}
