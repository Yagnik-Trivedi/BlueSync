// Put into receiver.html, room.html and remote.html. Needs the canvas `pic`; ctxTimeAt also
// `ctx` (AudioContext).
function ctxTimeAt(perfMs) {  // AudioContext time that is heard at performance time perfMs
  if (ctx.getOutputTimestamp) { const t = ctx.getOutputTimestamp();
    if (t.performanceTime) return t.contextTime + (perfMs - t.performanceTime) / 1000; }
  return ctx.currentTime + (perfMs - performance.now()) / 1000 - (ctx.outputLatency || ctx.baseLatency || 0);
}
// Picture message (crates/engine/src/cast.rs): time, size, then the squares that changed.
function readTiles(buf) {
  const d = new DataView(buf), tiles = [];
  for (let at = 13; at < d.byteLength;) {
    const len = d.getUint32(at + 4, true);
    tiles.push({ x: d.getUint16(at, true), y: d.getUint16(at + 2, true), jpeg: new Blob([new Uint8Array(buf, at + 8, len)], { type: 'image/jpeg' }) });
    at += 8 + len;
  }
  return { t: Number(d.getBigInt64(1, true)), w: d.getUint16(9, true), h: d.getUint16(11, true), tiles };
}
function paint(shots) {  // several pictures at once: only the newest version of each square
  const last = shots[shots.length - 1], newest = new Map();
  for (const s of shots) if (s.w === last.w && s.h === last.h) for (const t of s.tiles) newest.set(t.x + ',' + t.y, t);
  return Promise.all([...newest.values()].map(t => createImageBitmap(t.jpeg).then(b => ({ ...t, b })).catch(() => null))).then(all => {
    if (pic.width !== last.w || pic.height !== last.h) { pic.width = last.w; pic.height = last.h; }
    const c = pic.getContext('2d');
    for (const t of all) if (t) { c.drawImage(t.b, t.x, t.y); t.b.close(); }
  });
}
