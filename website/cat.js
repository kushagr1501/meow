// The Meow cat, the same pixel art and moves as in the app (cat.rs), for a canvas.
const Cat = (() => {
  const W = 54, H = 39;
  const BODY = [
    "......................................................",
    "......................................................",
    "................rr.............rr.....................",
    "...............rOOr...........rOOr....................",
    "..............rOOOOr.........rOOOOr...................",
    "..............rOkkOr.........rOkkOr...................",
    ".............rOkkkkOr.......rOkkkkOr..................",
    ".............rOkkkkOrrrrrrrrrOkkkkOr..................",
    ".............rOOOOOOOOOOOOOOOOOOOOOOooooooo...........",
    "............rOOOOOOOOOOOOOOOOOOOOOOOOOOdddOoo.........",
    "...........rOOOOOOOOOOOOOOOOOOOOOOOOOOOdddOOOoo.......",
    "...........rOOOOOOOOOOOOOOOOOOOOOOOOOOOdddOOOdOo......",
    "..........rOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddOOOdddo.....",
    "........oOrOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddOOOdddOo....",
    "........oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdOOOOdddOOo...",
    ".......oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdOOOOddOOOo...",
    ".......oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddOOOo...",
    "......oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdOOOOOo..",
    "......ooooOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOoooOOOOOOOOo..",
    "......oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOooOOOOOOOOOddo..",
    ".....oooooOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdddOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOooOOOOOOOOddOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOoooOOOOOdOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddo.",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdddo..",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOdddo..",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddddo...",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOddddo....",
    ".....oOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOOoooooooooo....."
  ];
  const KEYS = [
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    "......................................................",
    ".....ooooooooooooooooooooooooooooooooooo..............",
    ".....occccccccccccccccccccccccccccccttto..............",
    "....occowwwowwwowwwowwwowwwowwwwwwocttto..............",
    "....occommmommmommmommmommmommmmmmocttto..............",
    "....occoowwwowwwowwwowwwowwwowwwwwocttto..............",
    "...occooommmommmommmommmommmommmmmocttto..............",
    "...occowwwowwwowwwowwwowwwowwwwwwoccttto..............",
    "..occoommmommmommmommmommmommmmmmoccttto..............",
    "..occowwwowwwowwwwwwwwwwwwowwwowwoccttto..............",
    "..occommmommmommmmmmmmmmmmommmommoccttto..............",
    ".occccccccccccccccccccccccccccccccccttto..............",
    ".ottttttttttttttttttttttttttttttttttttto..............",
    ".ottttttttttttttttttttttttttttttttttttto..............",
    "oooooooooooooooooooooooooooooooooooooooo.............."
  ];
  const PAW = [".rrrrr.", "rOOOOOr", "oOOOOOo", "oOrOrOo", ".ooooo."];
  const HOME = [[11, 22], [29, 22]], LENS = [12, 26], LY = 14;
  const INK = { o: "#4a1c33", r: "#b2403a", d: "#b8423a", k: "#1e1a24", c: "#fcdeb4", t: "#e2b494", m: "#845462", w: "#fff0d0", x: "#ffffff", O: "#fe7e56" };
  const mod = (a, n) => ((a % n) + n) % n;
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

  const roll = u => {
    const a = Math.PI * 2 * u - Math.PI;
    return [clamp(Math.round(2.5 + 2.7 * Math.cos(a)), 0, 5), clamp(Math.round(1 + 1.2 * Math.sin(a)), 0, 2), 2, 3];
  };
  const typing = beat => {
    const along = n => [0, 3, -2, 2, -3, 1, 4, -1][mod(n, 8)], y = down => down ? 3 : -1;
    return [[along((beat + 1) >> 1), y(beat % 2 === 0)], [along((beat >> 1) * 3 + 1), y(beat % 2 !== 0)]];
  };

  // l: mood, t (since the mood began), age, still, strokes, struck, level, look [-1..1, -1..1], calm
  function pose(l) {
    const p = { down: 0, head: 0, ears: [0, 0], eyes: [Math.round(2.5 + 2.5 * l.look[0]), clamp(Math.round(.5 + .8 * l.look[1]), 0, 1), 2, 4], paws: [[0, 0], [0, 0]], glint: null, glasses: 0, smile: false, ask: l.mood === "ask", sleep: null };
    if (l.calm) {
      if (l.mood === "listen") { p.ears = [1, 1]; p.eyes = [2, 0, 3, 5]; }
      if (l.mood === "work") p.paws = [[0, 3], [0, -1]];
      if (l.mood === "done") { p.eyes = "happy"; p.smile = true; }
      if (l.mood === "roll") p.eyes = [3, 0, 2, 3];
      if (l.mood === "sleep") { p.eyes = "shut"; p.sleep = 2; }
      return p;
    }
    p.down = Math.round((1 - Math.min(1, l.age / .38)) ** 2 * 26);
    if ((l.age + 1.5) % 4.3 < .14) p.eyes = "shut";
    const open = p.eyes !== "shut";
    if (l.mood === "sleep" || (l.mood === "rest" && l.still > 45)) {
      p.eyes = "shut"; p.head = Math.floor(l.age * .5) % 2; p.sleep = Math.floor(l.age * 1.4) % 4;
    } else if (l.mood === "roll") {
      if (l.t % 2.2 < 1.3) p.eyes = roll(l.t % 2.2 / 1.3);
    } else if (l.mood === "rest") {
      const n = Math.floor(l.age / 6), u = l.age % 6;
      if (l.struck < .13) {
        p.paws[l.strokes % 2] = [[-1, 2, 0, 3][(l.strokes >> 1) % 4], 3];
        p.eyes = [l.strokes % 2 ? 4 : 1, 1, 2, 4];
      } else if (n > 0 && l.struck > 1.5) {
        if (n % 4 === 1 && u < 1.1) p.eyes = roll(u / 1.1);
        if (n % 4 === 2 && u < 1.3) { p.paws = typing(Math.floor(u * 11)); p.eyes = [1 + Math.floor(u * 3), 1, 2, 4]; }
        if (n % 4 === 3 && u < .6) p.ears[(n >> 2) % 2] = -(Math.floor(u * 9) % 2);
        if (n % 4 === 0 && u < 1) {
          p.paws[1] = [-7, u < .12 || u > .88 ? -3 : -5];
          p.glasses = u >= .2 && u < .7 ? -1 : 0;
          if (u > .35) p.glint = Math.floor((u - .35) * 22);
        }
      }
    } else if (l.mood === "listen") {
      const big = l.level > .3;
      p.ears = [1, 1]; p.head = big ? -1 : 0;
      if (open) p.eyes = [2, big ? 0 : 1, 3, big ? 5 : 4];
    } else if (l.mood === "work") {
      const u = l.t % 6;
      if (u > 4.6) p.eyes = roll((u - 4.6) / 1.4);
      else {
        const beat = Math.floor(l.t * 11);
        p.paws = typing(beat); p.head = (beat >> 1) % 2;
        if (open) p.eyes = [Math.floor(l.t * 5) % 6, 1, 2, 4];
        if (u > 2 && u < 2.7) p.glint = Math.floor((u - 2) * 22);
      }
    } else if (l.mood === "ask") {
      p.ears = [1, 1]; p.paws[1] = [5 + Math.floor(l.t * 4) % 2 * 2, -7];
      if (open) p.eyes = [4, 1, 2, 4];
    } else if (l.mood === "done") {
      p.smile = true;
      if (l.t < 1.8) {
        p.eyes = "happy";
        if (l.t < .9 && Math.floor(l.t * 6.6) % 2 === 0) { p.head = -1; p.paws = [[-1, -4], [1, -4]]; }
      }
    }
    return p;
  }

  function picture(l) {
    const p = pose(l), a = Array.from({ length: H }, () => Array(W).fill("."));
    const dot = (x, y, c) => { if (c !== "." && x >= 0 && x < W && y >= 0 && y < H) a[y][x] = c; };
    const fill = (x, y, w, h, c) => { for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) dot(i, j, c); };
    const stamp = (rows, x, y) => rows.forEach((r, j) => [...r].forEach((c, i) => dot(x + i, y + j, c)));
    const y = p.down + p.head, g = y + p.glasses;
    // Fur behind the head, so that no gap opens when it moves.
    for (let row = 13; row < 25; row++) [...BODY[row]].forEach((c, x) => { if (c === "O" || c === "d") dot(x, row + p.down, c); });
    BODY.forEach((r, row) => [...r].forEach((c, x) => {
      if (row < 7) dot(x, row + (x > 38 ? p.down : y) - p.ears[x > 24 ? 1 : 0], c);
      if (row > 5) dot(x, row + (row > 24 || x > (row < 17 ? 38 : 43) ? p.down : y), c);
    }));
    for (const x of LENS) {
      fill(x, LY + g, 7, 5, "w");
      if (p.eyes === "shut") { fill(x, LY + g, 7, 5, "O"); fill(x + 1, LY + 3 + g, 5, 1, "o"); }
      else if (p.eyes === "happy") {
        fill(x, LY + g, 7, 5, "O");
        for (const [i, j] of [[1, 3], [2, 2], [3, 1], [4, 2], [5, 3]]) { dot(x + i, LY + j + g, "o"); dot(x + i, LY + j - 1 + g, "o"); }
      } else fill(x + p.eyes[0], LY + p.eyes[1] + g, p.eyes[2], p.eyes[3], "k");
      if (p.glint !== null) for (let d = 0; d < 5; d++) for (let w = 0; w < 2; w++) { const i = p.glint - d + w; if (i >= 0 && i < 7) dot(x + i, LY + d + g, "x"); }
      fill(x - 1, LY - 2 + g, 9, 2, "o"); fill(x, LY + 5 + g, 7, 1, "o");
      fill(x - 1, LY + g, 1, 5, "o"); fill(x + 7, LY + g, 1, 5, "o");
      dot(x, LY + 4 + g, "o"); dot(x + 6, LY + 4 + g, "o");
    }
    fill(19, LY - 1 + g, 7, 1, "o"); fill(9, LY - 2 + g, 2, 2, "o"); fill(34, LY - 1 + g, 2, 1, "o");
    fill(21, 18 + y, 3, 1, "k"); dot(22, 19 + y, "k");
    p.smile ? stamp(["k..k..k", ".kk.kk."], 19, 20 + y) : stamp(["..k..", "kk.kk"], 20, 19 + y);
    stamp(KEYS, 0, 0);
    p.paws.forEach(([dx, dy], i) => {
      const x = HOME[i][0] + dx, py = HOME[i][1] + dy + Math.min(p.down, 4);
      if (dy > 0) for (let j = 27; j < 33; j++) for (let q = x - 1; q < x + 8; q++) if (a[j][q] === "w") a[j][q] = "m";
      if (p.down < 6) stamp(PAW, x, py);
    });
    if (p.ask) stamp([".ww.", "w..w", "...w", "..w.", "....", "..w."], 42, 1);
    if (p.sleep > 0) stamp(["www", ".w.", "www"], 39, 4);
    if (p.sleep > 1) stamp(["wwww", "..w.", ".w..", "wwww"], 44, 1);
    return a;
  }

  // Draws onto a 2d context. `note` recolours the "?" and the z's, which float outside the cat.
  function draw(ctx, l, x = 0, y = 0, cell = 1, note) {
    picture(l).forEach((r, j) => r.forEach((c, i) => {
      if (c === ".") return;
      ctx.fillStyle = note && c === "w" && j < 8 && i > 38 ? note : INK[c];
      ctx.fillRect(x + i * cell, y + j * cell, cell, cell);
    }));
  }
  const life = (o = {}) => ({ mood: "rest", t: 0, age: 0, still: 0, strokes: 0, struck: 9, level: 0, look: [.3, .4], calm: false, ...o });
  return { W, H, INK, draw, life };
})();
