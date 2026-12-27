"use strict";
// The player on a phone. It plays the computer's songs by itself, or steers
// the computer's player ("away").

// ── Helpers ─────────────────────────────────────────────────────────────────

const $ = (id) => document.getElementById(id);
const KEY = new URL(document.querySelector("link[rel=manifest]").href).searchParams.get("k");
const at = (path, params = {}) => `${path}?${new URLSearchParams({ ...params, k: KEY })}`;
const fmt = (s) => { s = Math.max(0, Math.floor(s || 0)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
const many = (n, one, more = one + "s") => `${n} ${n === 1 ? one : more}`;
const sum = (list) => list.reduce((a, s) => a + s.d, 0);
const long = (secs) => { const m = Math.round(secs / 60); return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`; };
const fold = (s) => s.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
const order = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" }).compare;

const store = {
  get(name, or) { try { return JSON.parse(localStorage.getItem(name)) ?? or; } catch { return or; } },
  set(name, value) { try { localStorage.setItem(name, JSON.stringify(value)); } catch { /* full, or not allowed */ } },
};

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  svg.setAttribute("class", "i");
  use.setAttribute("href", "#i-" + name);
  svg.append(use);
  return svg;
}

/** An element: h("div.row.now", { onclick }, "text", child, …) */
function h(spec, props, ...kids) {
  const [tag, ...names] = spec.split(".");
  const el = document.createElement(tag);
  if (names.length) el.className = names.join(" ");
  for (const [name, value] of Object.entries(props || {})) {
    if (value == null || value === false) continue;
    if (name.startsWith("on")) el.addEventListener(name.slice(2), value);
    else el.setAttribute(name, value === true ? "" : value);
  }
  el.append(...kids.flat().filter((k) => k != null && k !== false));
  return el;
}

const face = (button, name) => button.replaceChildren(icon(name));

let toastEnd = 0;
function toast(text, stays) {
  $("toast").textContent = text;
  $("toast").classList.add("open");
  clearTimeout(toastEnd);
  if (!stays) toastEnd = setTimeout(() => $("toast").classList.remove("open"), Math.max(2600, text.length * 60));
}

async function ask(path, params) {
  const r = await fetch(at(path, params));
  if (!r.ok) throw new Error(r.status);
  return r.json();
}

/** Tells the computer something that is of no use later. */
async function tell(path, params, body) {
  try {
    const r = await fetch(at(path, params), { method: "POST", body: body ? JSON.stringify(body) : undefined });
    if (r.ok) return true;
  } catch { /* said below */ }
  toast("Your computer can't be reached");
  return false;
}

/** … and something that must arrive, even if it takes days. */
const waiting = store.get("waiting", []);
let sending = false;
function later(path, params, body) {
  waiting.push([path, params, body || null]);
  store.set("waiting", waiting);
  send();
}
async function send() {
  if (sending) return;
  sending = true;
  while (waiting.length) {
    const [path, params, body] = waiting[0];
    try {
      const r = await fetch(at(path, params), { method: "POST", body: body ? JSON.stringify(body) : undefined, keepalive: true });
      if (r.status === 403 || r.status >= 500) break;
    } catch { break; }
    waiting.shift();
    store.set("waiting", waiting);
  }
  sending = false;
}

// ── What is kept on this phone ──────────────────────────────────────────────

const TABLES = ["kept", "sounds", "covers", "words", "misc"];
const base = new Promise((done) => {
  try {
    const open = indexedDB.open("player", 1);
    open.onupgradeneeded = () => TABLES.forEach((t) => open.result.createObjectStore(t));
    open.onsuccess = () => done(open.result);
    open.onerror = () => done(null);
  } catch { done(null); }
});

async function table(names, mode, act) {
  const db = await base;
  if (!db) return mode === "readonly" ? undefined : Promise.reject(new Error("no storage"));
  return new Promise((done, fail) => {
    const t = db.transaction(names, mode);
    const asked = act((name) => t.objectStore(name));
    t.oncomplete = () => done(asked && asked.result);
    t.onerror = t.onabort = () => fail(t.error);
  });
}

const kept = new Map(); // key → { song, bytes, type }
const read = (name, key) => table([name], "readonly", (t) => t(name).get(key)).catch(() => undefined);

async function keep(songs, quietly) {
  const todo = songs.filter((s) => !s.yt && !kept.has(s.k));
  if (!todo.length) return quietly || toast("Already on this phone");
  if (navigator.storage && navigator.storage.persist) navigator.storage.persist().catch(() => {});
  let n = 0;
  for (const s of todo) {
    if (!quietly) toast(todo.length > 1 ? `Keeping ${++n} of ${todo.length}: ${s.t}` : `Keeping ${s.t}…`, true);
    try {
      const sound = await fetch(at(`/audio/${s.k}`));
      if (!sound.ok) throw new Error("sound");
      const type = sound.headers.get("content-type");
      const [bytes, cover, words] = await Promise.all([
        sound.arrayBuffer(),
        fetch(coverLink(s, true)).then((r) => (r.ok ? r.arrayBuffer() : null)),
        ask(`/api/lyrics/${s.k}`, { want: wants_() }).catch(() => null),
      ]);
      const about = { song: s, bytes: bytes.byteLength, type };
      await table(["kept", "sounds", "covers", "words"], "readwrite", (t) => {
        t("kept").put(about, s.k);
        t("sounds").put(bytes, s.k);
        if (cover) t("covers").put(cover, s.k);
        if (words && !words.error) t("words").put(words, s.k);
      });
      kept.set(s.k, about);
      document.querySelectorAll(`[data-k="${s.k}"] span`).forEach((el) => el.prepend(icon("kept")));
    } catch (e) {
      const full = e && e.name === "QuotaExceededError";
      return toast(full ? "There is no room left on this phone" : e && e.message === "no storage" ? "This browser doesn't let pages keep anything" : "It didn't arrive. Is your computer on?");
    }
  }
  if (!quietly) toast(todo.length > 1 ? `${many(todo.length, "song")} on this phone now` : "On this phone now");
  render();
}

async function letGo(keys) {
  await table(["kept", "sounds", "covers", "words"], "readwrite", (t) => {
    for (const k of keys) for (const name of ["kept", "sounds", "covers", "words"]) t(name).delete(k);
  }).catch(() => {});
  keys.forEach((k) => kept.delete(k));
  render();
}

// ── The library ─────────────────────────────────────────────────────────────

let lib = { v: -1, songs: [], playlists: [], mixes: [], recent: [], faces: [], own: {}, hidden: [], lyrics: {} };
const byKey = new Map();

function take(news) {
  lib = { ...lib, ...news };
  byKey.clear();
  for (const { song } of kept.values()) byKey.set(song.k, { ...song, gone: true });
  for (const s of lib.songs) byKey.set(s.k, s);
  // The queue's songs may have other names or likes by now.
  for (const list of [q.list, q.plain]) list.forEach((s, i) => { list[i] = byKey.get(s.k) || s; });
}

let refreshing = false;
async function refresh() {
  // (With the screen off it can wait.)
  if (refreshing || (document.hidden && lib.v > 0)) return;
  refreshing = true;
  try {
    const news = await ask("/api/library");
    take(news);
    render();
    show();
    table(["misc"], "readwrite", (t) => t("misc").put(news, "library")).catch(() => {});
    if (options.keepLiked) keep(lib.songs.filter((s) => s.h), true);
  } catch { /* the event stream tells when it is worth another try */ }
  refreshing = false;
}

const songsBy = {
  title: (a, b) => order(a.t, b.t),
  artist: (a, b) => order(a.a, b.a) || order(a.l, b.l) || songsBy.track(a, b),
  added: (a, b) => b.m - a.m,
  played: (a, b) => b.n - a.n || order(a.t, b.t),
  track: (a, b) => (a.o[0] || 0) - (b.o[0] || 0) || (a.o[1] || 1e4) - (b.o[1] || 1e4) || order(a.t, b.t),
};
const isHidden = (name, album) => lib.hidden.some(([n, a]) => same(n, name) && a === album);

const same = (a, b) => a.toLowerCase() === b.toLowerCase();

/** Names of a kind, each with its songs: "a" artists, "l" albums, "g" genres. */
function groups(kind) {
  const out = new Map(); // by the name in small letters
  for (const s of lib.songs) {
    const name = s[kind];
    if (!name || (kind !== "g" && isHidden(name, kind === "l"))) continue;
    const id = name.toLowerCase();
    if (!out.has(id)) out.set(id, [name, []]);
    out.get(id)[1].push(s);
  }
  return [...out.values()].sort(([a], [b]) => order(a, b));
}

/** The songs of a page. */
function songsOf(r) {
  const [kind, name] = split(r);
  const all = lib.songs;
  switch (kind) {
    case "songs": return all.slice().sort(songsBy[store.get("sort", "title")] || songsBy.title);
    case "liked": return all.filter((s) => s.h).sort(songsBy.title);
    case "recent": return lib.recent.map((k) => byKey.get(k)).filter(Boolean);
    case "most": return all.filter((s) => s.n).sort(songsBy.played);
    case "new": return all.slice().sort(songsBy.added);
    case "kept": return [...kept.keys()].map((k) => byKey.get(k)).filter(Boolean).sort(songsBy.title);
    case "artist": return all.filter((s) => same(s.a, name)).sort(songsBy.played);
    case "album": return all.filter((s) => same(s.l, name)).sort(songsBy.track);
    case "genre": return all.filter((s) => same(s.g, name)).sort(songsBy.artist);
    case "mix": return (((lib.mixes || []).find(([n]) => n === name) || [])[2] || []).map((k) => byKey.get(k)).filter(Boolean);
    case "playlist": return ((lib.playlists.find(([n]) => n === name) || [])[1] || []).map((k) => byKey.get(k)).filter(Boolean);
  }
  return [];
}

function like(s) {
  if (s.yt) return add(s);
  const on = !s.h;
  s.h = on;
  later("/api/like", { key: s.k, on: on ? 1 : 0 });
  toast(on ? "Added to your liked songs" : "Not liked any more");
  if (on && options.keepLiked) keep([s], true);
  render();
  show();
}

/** It isn't played any more unless it is picked, or is played again. */
function unwanted(s) {
  s.u = !s.u;
  later("/api/unwanted", { key: s.k, on: s.u ? 1 : 0 });
  toast(s.u ? "It won't be played any more, unless you pick it" : "It is played again");
  if (s.u && !away) {
    const now = current(), other = (x) => x === now || x.k !== s.k;
    const before = q.list.slice(0, q.at).filter((x) => !other(x)).length;
    q.list = q.list.filter(other);
    q.plain = q.plain.filter(other);
    q.at -= before;
    remember();
    if (now && now.k === s.k && wants) step(1);
  }
  render();
  show();
}

async function add(s) {
  toast(`Adding ${s.t}…`, true);
  const r = await fetch(at("/api/add", { id: s.yt }), { method: "POST" }).then((r) => r.json()).catch(() => ({ error: "Your computer can't be reached" }));
  toast(r.error || `${s.t} is in your library now`);
}

// ── Playing ─────────────────────────────────────────────────────────────────

const audio = $("audio");
const q = { list: [], plain: [], at: 0, shuffle: false, repeat: "off" };
let away = false;       // the computer plays
let here = { song: null, playing: false, volume: 1, at: 0, got: 0 };
let line = false;       // the computer can be reached
let loaded = false;     // the audio element has the song
let from = 0;           // where it goes on when it does
let wants = false;      // it is to play
let turn = 0;
let hearing = null, heard = 0, before = 0, began = 0;
let broken = 0;         // songs in a row that couldn't be played
let tries = 0;          // of the one meant to play
let stuck = 0;          // since when it waits for the computer
const sleep = { end: 0, song: false };
const ready = new Map(); // key → address of the whole sound

const current = () => (away ? here.song : q.list[q.at]);
const playing = () => (away ? here.playing : wants);
const duration = () => { const s = current(); return !away && loaded && Number.isFinite(audio.duration) ? audio.duration : s ? s.d : 0; };
function position() {
  if (!away) return loaded && audio.readyState ? audio.currentTime : from;
  return Math.min(here.at + (here.playing ? (performance.now() - here.got) / 1000 : 0), here.song ? here.song.d : 0);
}
const placeOf = (list, s) => list.findIndex((x) => x.k === s.k);
const playable = (s) => line || kept.has(s.k) || ready.has(s.k);

/** Gets a song's whole sound: it starts at once then, also with the screen off.
    Returns the computer's answer if it can't have it. */
async function prepare(s) {
  if (!s || ready.has(s.k)) return;
  const about = kept.get(s.k);
  const bytes = about && (await read("sounds", s.k));
  let blob;
  if (bytes) blob = new Blob([bytes], { type: about.type });
  else {
    try {
      const r = await fetch(at(`/audio/${s.k}`));
      if (!r.ok) return r;
      blob = await r.blob();
    } catch { return; }
  }
  if (!ready.has(s.k)) ready.set(s.k, URL.createObjectURL(blob));
  // Only those around the playing one stay.
  const near = new Set([q.at - 1, q.at, q.at + 1].map((i) => q.list[i] && q.list[i].k).concat(s.k));
  for (const [k, url] of ready) if (!near.has(k)) { URL.revokeObjectURL(url); ready.delete(k); }
}

async function load(i, start = 0, play = true) {
  count();
  turn++;
  const s = q.list[i];
  if (!s) return;
  Object.assign(q, { at: i });
  from = start; wants = play; loaded = false;
  hearing = s; began = Math.floor(Date.now() / 1000);
  tries = stuck = 0;
  if (i >= q.list.length - 1) goOn();
  show();
  remember();
  // Nothing is fetched before it is to play.
  if (play) sound();
  else { audio.pause(); audio.removeAttribute("src"); }
}

/** Has the song in turn sound, `from` where it is to go on. */
async function sound() {
  const mine = turn, s = q.list[q.at];
  if (kept.has(s.k) && !ready.has(s.k)) {
    audio.pause();
    await prepare(s);
    if (mine !== turn) return;
  }
  loaded = true;
  audio.src = ready.get(s.k) || at(`/audio/${s.k}`);
  begin();
}

function begin() {
  const p = audio.play();
  if (p) p.catch((e) => { if (e.name === "NotAllowedError") { wants = false; show(); toast("Tap play to start"); } });
}

/** Plays a list from one of its songs on. */
async function playList(list, i = 0, shuffle = q.shuffle) {
  list = list.slice();
  if (!list.length) return;
  if (away) {
    if (shuffle && i === null) list = mixed(list);
    const ok = await tell("/api/play", {}, { songs: list.map((s) => s.k), at: i || 0 });
    if (ok) toast("Playing on your computer");
    return;
  }
  const first = i === null ? null : list[i];
  if (!line) list = list.filter(playable);
  if (!list.length || (first && !playable(first))) return toast("Your computer can't be reached, and this isn't on the phone");
  q.plain = list.slice();
  q.shuffle = shuffle;
  if (shuffle) {
    const rest = list.filter((s) => s !== first && !s.u);
    q.list = first ? [first, ...mixed(rest, first)] : mixed(rest.length ? rest : list);
    load(0);
  } else {
    q.list = list;
    load(first ? list.indexOf(first) : 0);
  }
}

/** Shuffled, with the same artist not twice in a row where it can be helped. */
function mixed(list, last) {
  const rest = list.slice(), out = [];
  for (let i = rest.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [rest[i], rest[j]] = [rest[j], rest[i]];
  }
  let artist = last && last.a;
  while (rest.length) {
    const i = Math.max(0, rest.findIndex((s) => s.a !== artist));
    out.push(...rest.splice(i, 1));
    artist = out[out.length - 1].a;
  }
  return out;
}

/** The queue is about to end: songs that go with it follow. */
async function goOn() {
  if (!options.goOn || q.repeat !== "off") return;
  const last = q.list[q.list.length - 1];
  if (last.yt && line) {
    // YouTube knows better what goes with one of its songs.
    const found = await ask(`/api/radio/${last.k}`).catch(() => null);
    if (q.list[q.list.length - 1] !== last) return;
    const more = ((found && found.songs) || []).map((s) => byKey.get(s.k) || s).filter((s) => !q.list.some((x) => x.k === s.k));
    if (more.length) {
      q.list.push(...more);
      q.plain.push(...more);
      remember();
      prepare(q.list[q.at + 1]);
      if ($("player").dataset.view === "queue") upnext();
      return;
    }
  }
  const lately = q.list.slice(-10), there = new Set(q.list.slice(-40).map((s) => s.k));
  const alike = (s) => lately.reduce((n, l) => n + (l.a === s.a ? 3 : 0) + (s.g && l.g === s.g ? 2 : 0), 1);
  const found = lib.songs.filter((s) => !there.has(s.k) && !s.u && playable(s)).map((s) => [alike(s) * (0.3 + 0.7 * Math.random()), s]);
  const more = found.sort((a, b) => b[0] - a[0]).slice(0, 10).map(([, s]) => s);
  q.list.push(...more);
  q.plain.push(...more);
}

function toggle() {
  if (away) {
    Object.assign(here, { at: position(), got: performance.now(), playing: !here.playing });
    tell("/cmd", { c: here.playing ? "play" : "pause" });
    return show();
  }
  if (!current()) return;
  if (wants) { wants = false; audio.pause(); }
  else if (!loaded) load(q.at, from);
  else { wants = true; begin(); }
  show();
}

function step(by, itself) {
  if (away) return tell("/cmd", { c: by > 0 ? "next" : "prev" });
  if (!q.list.length) return;
  if (by < 0 && position() > 3) return seek(0);
  if (itself && sleep.song) {
    sleep.song = false;
    return load(q.list[q.at + 1] ? q.at + 1 : q.at, 0, false);
  }
  if (itself && q.repeat === "one") { count(); audio.currentTime = 0; return begin(); }
  let i = q.at + by;
  while (q.list[i] && !playable(q.list[i])) i += by;
  if (i >= q.list.length) {
    if (q.repeat === "off") return load(0, 0, false);
    i = 0;
  }
  load(Math.max(0, i));
}

function seek(to) {
  to = Math.max(0, Math.min(to, duration() || 0));
  if (away) {
    Object.assign(here, { at: to, got: performance.now() });
    tell("/cmd", { c: "seek", t: to.toFixed(2) });
  } else if (loaded && audio.readyState) audio.currentTime = to;
  else from = to;
  progress();
}

/** What was heard long enough is told to the computer, for the statistics. */
function count() {
  const s = hearing;
  if (s && !s.yt && (heard >= 30 || heard >= s.d / 2) && heard > 5) later("/api/played", { key: s.k, secs: Math.round(heard), at: began });
  heard = 0;
}

function remember() {
  const start = Math.max(0, q.at - 50), part = (l) => l.slice(0, 400);
  store.set("queue", { list: q.list.slice(start, start + 400), plain: part(q.plain), at: q.at - start, shuffle: q.shuffle, repeat: q.repeat });
  store.set("place", position());
}

audio.addEventListener("loadedmetadata", () => { if (from > 0) audio.currentTime = from; from = 0; progress(); });
audio.addEventListener("playing", () => {
  broken = 0;
  show();
  setTimeout(() => prepare(q.repeat === "one" ? null : q.list[q.at + 1] || (q.repeat === "all" && q.list[0])), 3000);
});
audio.addEventListener("waiting", show);
audio.addEventListener("play", () => { wants = true; show(); });
// Somebody calls, or the earphones are gone.
audio.addEventListener("pause", () => { if (loaded && !audio.ended && wants) { wants = false; show(); } remember(); });
audio.addEventListener("ended", () => step(1, true));
audio.addEventListener("error", async () => {
  if (!loaded || !wants) return;
  const mine = turn, s = current();
  from = position();
  loaded = false;
  // One from YouTube: the computer knows why it can't have it.
  if (s.yt && line && !ready.has(s.k)) {
    const no = await prepare(s);
    if (mine !== turn || !wants) return;
    if (ready.has(s.k)) return sound();
    if (no) {
      toast(`Can't play “${s.t}”: ${await no.text()}`);
      // (503: it can't have the others either.)
      const next = q.list.findIndex((x, i) => i > q.at && (no.status !== 503 || !x.yt));
      if (next > 0 && ++broken < 4) return load(next);
      wants = false; broken = 0;
      return show();
    }
  }
  // Browsers stumble now and then over a sound that is fine.
  if (tries++ < 3) {
    await new Promise((r) => setTimeout(r, 150 * (tries - 1)));
    return mine === turn && wants && !loaded ? sound() : undefined;
  }
  const there = await fetch(at("/api/queue"), { signal: AbortSignal.timeout(5000) }).then((r) => r.ok, () => false);
  if (mine !== turn || !wants) return;
  if (there) {
    toast(`${current().t} couldn't be played`);
    if (++broken < 4) return step(1);
    wants = false; broken = 0;
    return show();
  }
  gone();
  connect();
  // What is on the phone goes on; else it waits for the computer.
  if (q.list.slice(q.at + 1).some(playable)) return step(1);
  stuck = Date.now();
  show();
});
let saved = 0;
audio.addEventListener("timeupdate", () => {
  const passed = audio.currentTime - before;
  before = audio.currentTime;
  if (passed > 0 && passed < 2) heard += passed;
  if (Date.now() - saved > 5000) { saved = Date.now(); store.set("place", position()); }
  if (sleep.end && Date.now() >= sleep.end) { sleep.end = 0; wants = false; audio.pause(); show(); }
  progress();
});
addEventListener("pagehide", () => { count(); remember(); });
// iPhones let a page play by itself once it has been touched.
document.addEventListener("click", () => { if (!audio.src) audio.load(); }, { once: true, capture: true });

/** Moves the music between the phone and the computer, at the same spot. */
async function playOn(computer) {
  if (computer === away) return;
  if (computer) {
    if (!line) return toast("Your computer can't be reached");
    const s = current(), was = wants, spot = position();
    count();
    wants = false;
    audio.pause();
    away = true;
    if (s && was) await tell("/api/play", {}, { songs: q.list.map((s) => s.k), at: q.at, from: spot, play: true });
  } else {
    const theirs = here.song && (await ask("/api/queue").catch(() => null));
    away = false;
    if (theirs && theirs.songs.length && theirs.playing) {
      tell("/cmd", { c: "pause" });
      const spot = position_(theirs);
      q.list = theirs.songs.map((s) => byKey.get(s.k) || s);
      q.plain = q.list.slice();
      load(Math.min(theirs.at, q.list.length - 1), spot);
    }
  }
  drawn = null;
  show();
  upnext();
}
const position_ = (theirs) => theirs.from + 0.3;

// ── The computer's news ─────────────────────────────────────────────────────

let waved = false; // the note about the computer's music was put away
let es = null, news_ = 0; // when something came last
function connect() {
  if (es) es.close();
  es = new EventSource(at("/events", { app: 1 }));
  news_ = Date.now();
  es.addEventListener("ping", () => { news_ = Date.now(); });
  es.addEventListener("state", (e) => {
    news_ = Date.now();
    const news = JSON.parse(e.data), other = (here.song && here.song.k) !== (news.song && news.song.k);
    here = { ...news, got: performance.now() };
    if (news.v && news.v !== lib.v) refresh();
    if (!line) {
      line = true;
      send();
      if (lib.v > 0) render();
      if (stuck && wants && !loaded && !away) {
        // (Not hours later, out of the blue.)
        if (Date.now() - stuck < 180000) sound();
        else wants = false;
      }
      stuck = 0;
    }
    if (other) waved = false;
    note();
    show();
    if (away && $("player").dataset.view === "queue") upnext();
  });
  es.onerror = gone;
}
function gone() {
  if (line) { line = false; lost = Date.now(); render(); }
  note();
}
/** After a rest a connection may be dead without saying so, and some browsers give up after an error. */
function reconnect() {
  if (es && (es.readyState === 2 || Date.now() - news_ > 40000)) connect();
  else if (line && waiting.length) send();
}
setInterval(reconnect, 5000);
addEventListener("online", () => { if (!line) connect(); });

let lost = Date.now(), soonFar = 0;
function note() {
  const box = $("note"), gone = Date.now() - lost;
  clearTimeout(soonFar);
  if (!line && gone < 3500) {
    // Not for every little gap.
    soonFar = setTimeout(note, 3600 - gone);
  } else if (!line) {
    box.replaceChildren(kept.size ? "Your computer can't be reached. What is on this phone still plays." : "Your computer can't be reached. Is the player open there?");
    box.hidden = false;
  } else if (here.speaker) {
    box.replaceChildren("The terminal player plays through this phone.", h("button", { onclick: () => { location.href = at("/"); } }, "Go there"));
    box.hidden = false;
  } else if (!away && here.playing && here.song && !wants && !waved) {
    box.replaceChildren(`Your computer plays ${here.song.t}.`, h("button", { onclick: () => { playOn(true); note(); } }, "Steer it"), h("button", { onclick: () => { waved = true; note(); } }, "Not now"));
    box.hidden = false;
  } else box.hidden = true;
}

// ── The player's display ────────────────────────────────────────────────────

let drawn = null;
function show() {
  const s = current(), on = playing(), wait = !away && wants && (!loaded || audio.readyState < 3);
  $("mini").hidden = !s;
  $("player").classList.toggle("playing", on);
  $("player").classList.toggle("away", away);
  for (const b of [$("play"), $("miniplay")]) {
    if (b.dataset.on !== String(on)) { b.dataset.on = on; face(b, on ? "pause" : "play"); b.setAttribute("aria-label", on ? "Pause" : "Play"); }
    b.classList.toggle("waiting", wait);
  }
  $("where").lastElementChild.textContent = away ? "Your computer" : "This phone";
  if ($("device").dataset.away !== String(away)) { $("device").dataset.away = away; face($("device"), away ? "computer" : "phone"); }
  $("device").classList.toggle("on", away);
  $("shuffle").classList.toggle("on", !away && q.shuffle);
  $("shuffle").style.visibility = $("repeat").style.visibility = away ? "hidden" : "";
  if ($("repeat").dataset.on !== q.repeat) { $("repeat").dataset.on = q.repeat; face($("repeat"), q.repeat === "one" ? "once" : "repeat"); }
  $("repeat").classList.toggle("on", q.repeat !== "off");
  if (away && !$("volume").classList.contains("held")) $("volume").style.setProperty("--p", here.volume);
  if (!s) { if ($("player").classList.contains("open")) shut(); return; }

  const liked = !!(byKey.get(s.k) || s).h;
  if ($("like").dataset.on !== String(liked)) { $("like").dataset.on = liked; face($("like"), liked ? "liked" : "like"); $("like").classList.toggle("on", liked); }
  const stamp = [s.k, s.t, s.a, away].join("\n");
  if (drawn !== stamp) {
    drawn = stamp;
    const mini = $("miniopen");
    mini.querySelector("b").textContent = $("title").textContent = s.t;
    $("artist").textContent = s.a || "Unknown artist";
    mini.querySelector("small").textContent = away ? `On your computer · ${s.a}` : s.a;
    paint(mini.querySelector("img"), s, false);
    paint($("tiny"), s, false);
    paint($("cover"), s, true).then(glow);
    document.querySelectorAll(".row.now").forEach((r) => r.classList.remove("now"));
    document.querySelectorAll(`.row[data-k="${s.k}"]`).forEach((r) => r.classList.add("now"));
    media(s);
    fetchWords(s);
    if ($("player").dataset.view === "queue") upnext();
  }
  if ("mediaSession" in navigator) navigator.mediaSession.playbackState = away ? "none" : on ? "playing" : "paused";
  progress();
}

let held = false; // a finger is on the progress bar
function progress() {
  const now = position(), all = duration(), part = all ? Math.min(1, now / all) : 0;
  $("miniline").style.transform = `scaleX(${part})`;
  if (held || !$("player").classList.contains("open")) return;
  $("seek").style.setProperty("--p", part);
  $("seek").setAttribute("aria-valuetext", `${fmt(now)} of ${fmt(all)}`);
  $("pos").textContent = fmt(now);
  $("left").textContent = "-" + fmt(all - now);
  const b = $("sleep"), left = sleep.end - Date.now();
  b.classList.toggle("on", sleep.song || sleep.end > 0);
  b.lastElementChild.textContent = sleep.song ? "This song" : sleep.end ? (left > 60000 ? `${Math.ceil(left / 60000)} min` : fmt(left / 1000)) : "";
}
setInterval(() => { if (away && !document.hidden) progress(); }, 500);

const pictures = new Map();
async function keptCover(k) {
  if (!kept.has(k)) return null;
  if (!pictures.has(k)) {
    const bytes = await read("covers", k);
    pictures.set(k, bytes ? URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })) : null);
  }
  return pictures.get(k);
}

/** Shows a song's cover in an image; done when it is there. */
function paint(img, s, large) {
  const src = coverLink(s, large);
  return new Promise((done) => {
    img.onload = () => done(img);
    img.onerror = async () => {
      img.onerror = () => { img.onerror = null; img.src = "/icon-512.png"; };
      img.src = (await keptCover(s.k)) || "/icon-512.png";
    };
    img.src = src;
  });
}

/** The cover's colours behind the player: so few points that they run into each other. */
function glow(img) {
  try {
    const c = document.createElement("canvas");
    c.width = c.height = 6;
    c.getContext("2d").drawImage(img, 0, 0, 6, 6);
    const smooth = document.createElement("canvas");
    smooth.width = smooth.height = 48;
    const g = smooth.getContext("2d");
    g.imageSmoothingQuality = "high";
    g.drawImage(c, 0, 0, 48, 48);
    $("glow").style.backgroundImage = `url(${smooth.toDataURL("image/jpeg", 0.8)})`;
  } catch { /* only decoration */ }
}

function media(s) {
  if (!("mediaSession" in navigator) || away) return;
  const src = new URL(coverLink(s, true), location.href).href;
  navigator.mediaSession.metadata = new MediaMetadata({ title: s.t, artist: s.a, album: s.l || "", artwork: [{ src, sizes: "720x720", type: "image/jpeg" }] });
}
if ("mediaSession" in navigator) {
  const handle = (what, act) => { try { navigator.mediaSession.setActionHandler(what, act); } catch { /* not there */ } };
  handle("play", () => { if (!wants) toggle(); });
  handle("pause", () => { if (wants) toggle(); });
  handle("nexttrack", () => step(1));
  handle("previoustrack", () => step(-1));
  handle("seekto", (e) => seek(e.seekTime));
}

// ── The words ───────────────────────────────────────────────────────────────

const options = { goOn: true, keepLiked: false, words: 24, ...store.get("options", {}) };
const extra = (name) => options[name] ?? !!lib.lyrics[name];
const wants_ = () => ["above", "read", "translate"].filter(extra).join(",");
let words = { k: null, lines: [] };
let sung = -1, touched = 0;

async function fetchWords(s) {
  const mine = s.k, stamp = s.k + wants_() + extra("above") + extra("read") + extra("translate");
  if (words.stamp === stamp) return;
  if (words.k !== s.k) { words = { k: s.k, stamp, lines: [], loading: true }; drawWords(); }
  let found;
  try { found = await ask(`/api/lyrics/${s.k}`, { want: wants_() }); } catch { found = (await read("words", s.k)) || { note: "The lyrics can't be fetched right now" }; }
  if (!current() || current().k !== mine) return;
  words = { k: s.k, stamp: found.error ? null : stamp, lines: [], ...found };
  drawWords();
}

function drawWords() {
  const box = $("words"), lines = words.lines || [];
  sung = -1;
  touched = 0;
  box.style.setProperty("--words", options.words + "px");
  box.classList.toggle("synced", !!words.synced);
  if (!lines.length) return box.replaceChildren(h("div.empty", null, words.loading ? "Looking for the lyrics…" : words.note || words.error || "No lyrics for this song"));
  box.classList.toggle("above", lines.some((l) => l[2]));
  box.replaceChildren(...lines.map(([t, text, pieces, read, meant]) => {
    const p = h("p", { onclick: words.synced && (() => { seek(t); touched = 0; }) });
    if (pieces) p.append(...pieces.map(([part, above]) => (above ? h("ruby", null, part, h("rt", null, above)) : part)));
    else p.append(text.trim() || "♪");
    if (read) p.append(h("small", null, read));
    if (meant) p.append(h("small", null, meant));
    return p;
  }));
  box.scrollTop = 0;
  if (words.synced) requestAnimationFrame(follow);
}
for (const ev of ["wheel", "touchstart", "touchmove"]) $("words").addEventListener(ev, () => { touched = Date.now(); }, { passive: true });

let following = false;
function follow() {
  if (following) return;
  following = true;
  const next = () => {
    if (document.hidden || !words.synced || $("player").dataset.view !== "lyrics" || !$("player").classList.contains("open")) { following = false; return; }
    const now = position() + 0.12, lines = words.lines, box = $("words");
    let i = -1;
    while (i + 1 < lines.length && lines[i + 1][0] <= now) i++;
    // The one sung before it glides away; after touching them, they rest a while.
    if (i !== sung && box.children[i < 0 ? 0 : i]) {
      if (box.children[sung]) box.children[sung].classList.remove("now");
      if (i >= 0) box.children[i].classList.add("now");
      const first = sung < 0;
      sung = i;
      if (Date.now() - touched > 4000) centre(first);
    }
    requestAnimationFrame(next);
  };
  requestAnimationFrame(next);
}
function centre(atOnce) {
  const box = $("words"), p = box.children[Math.max(0, sung)];
  if (p) box.scrollTo({ top: p.offsetTop + p.offsetHeight / 2 - box.clientHeight * 0.42, behavior: atOnce ? "auto" : "smooth" });
}
document.addEventListener("visibilitychange", () => { if (!document.hidden) { reconnect(); if (here.v && here.v !== lib.v) refresh(); sung = -1; follow(); show(); } });

// ── Up next ─────────────────────────────────────────────────────────────────

async function upnext() {
  const box = $("upnext");
  if (away) {
    const theirs = await ask("/api/queue").catch(() => null);
    if (!theirs || !away) return;
    const rest = theirs.songs.slice(theirs.at + 1);
    return fill(box, rest, (s, i) => row(s, { act: () => tell("/cmd", { c: "jump", n: theirs.first + theirs.at + 1 + i }), menu: false }), h("h3", null, rest.length ? "Next on your computer" : "Nothing comes after this song"));
  }
  const rest = q.list.slice(q.at + 1);
  const top = h("h3", null, rest.length ? `Next up · ${many(rest.length, "song")}` : "Nothing comes after this song", rest.length > 0 && h("button", { onclick: () => { q.list.length = q.at + 1; q.plain = q.list.slice(); remember(); upnext(); } }, "Clear"));
  fill(box, rest, (s, i) => {
    const el = row(s, { act: () => load(q.at + 1 + i), menu: false },
      h("button", { "aria-label": "Take it out", onclick: (e) => { e.stopPropagation(); q.list.splice(q.at + 1 + i, 1); remember(); upnext(); } }, icon("close")),
      h("button.handle", { "aria-label": "Move", onclick: (e) => e.stopPropagation(), onpointerdown: (e) => move(e, el, i) }, icon("handle")));
    return el;
  }, top);
}

function move(e, el, i) {
  e.preventDefault();
  const box = $("upnext"), all = [...box.querySelectorAll(".row")], height = el.offsetHeight, from = e.clientY, top = box.scrollTop;
  let to = i;
  el.classList.add("moving");
  e.target.setPointerCapture(e.pointerId);
  const go = (e) => {
    const box_ = box.getBoundingClientRect();
    if (e.clientY > box_.bottom - 50) box.scrollTop += 8;
    if (e.clientY < box_.top + 50) box.scrollTop -= 8;
    const by = e.clientY - from + box.scrollTop - top;
    to = Math.max(0, Math.min(all.length - 1, i + Math.round(by / height)));
    el.style.transform = `translateY(${by}px)`;
    all.forEach((r, j) => { if (r !== el) r.style.transform = j > i && j <= to ? `translateY(-${height}px)` : j < i && j >= to ? `translateY(${height}px)` : ""; });
  };
  const end = () => {
    removeEventListener("pointermove", go);
    removeEventListener("pointerup", end);
    removeEventListener("pointercancel", end);
    const [s] = q.list.splice(q.at + 1 + i, 1);
    q.list.splice(q.at + 1 + to, 0, s);
    if (!q.shuffle) q.plain = q.list.slice();
    remember();
    const spot = box.scrollTop;
    upnext().then(() => { box.scrollTop = spot; });
  };
  addEventListener("pointermove", go);
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
}

function enqueue(songs, soon) {
  if (!songs.length) return;
  if (away) return tell("/api/queue", {}, { songs: songs.map((s) => s.k), next: !!soon }).then((ok) => ok && toast(soon ? "Next on your computer" : "In your computer's queue"));
  if (!q.list.length) return playList(songs, 0, false);
  q.list.splice(soon ? q.at + 1 : q.list.length, 0, ...songs);
  const spot = placeOf(q.plain, q.list[q.at]);
  q.plain.splice(soon && spot >= 0 ? spot + 1 : q.plain.length, 0, ...songs);
  toast(soon ? "Plays next" : "Added to the queue");
  remember();
  prepare(q.list[q.at + 1]);
}

// ── Parts of the pages ──────────────────────────────────────────────────────

/** Many rows, made when they are about to be seen. */
function fill(box, list, make, ...top) {
  let n = 0;
  const parts = 50, root = box.classList.contains("scroll") ? box : $("page");
  box.replaceChildren(...top.filter(Boolean));
  const seen = new IntersectionObserver((hits) => { if (hits.some((e) => e.isIntersecting)) more(); }, { root, rootMargin: "900px" });
  function more() {
    seen.disconnect();
    const end = Math.min(list.length, n + parts), part = document.createDocumentFragment();
    for (; n < end; n++) part.append(make(list[n], n));
    box.append(part);
    if (n < list.length) seen.observe(box.lastElementChild);
  }
  more();
  box.more = () => n < list.length && (more(), true);
  return box;
}

function picture(src, instead) {
  const none = () => h("div.none", null, icon(instead));
  if (!src) return none();
  const img = h("img", { alt: "", loading: "lazy", decoding: "async" });
  img.onerror = () => img.replaceWith(none());
  img.src = src;
  return img;
}
/** (With the file's date, or the browser would keep showing the old one after it was changed.) */
const coverLink = (s, large) => at(`/cover/${s.k}`, { ...(large ? {} : { s: "small" }), v: (byKey.get(s.k) || s).m || 0 });
function songPicture(s, large) {
  const img = h("img", { alt: "", loading: "lazy", decoding: "async" });
  img.onerror = async () => {
    const mine = await keptCover(s.k);
    if (mine && img.src !== mine) img.src = mine;
    else img.replaceWith(h("div.none", null, icon("genre")));
  };
  img.src = coverLink(s, large);
  return img;
}
/** Four of its songs, of different albums if there are enough. */
const four = (songs) => {
  const first = songs.filter((s, i) => s.l && songs.findIndex((o) => o.l === s.l) === i);
  return [...first, ...songs.filter((s) => !first.includes(s))].slice(0, 4);
};
/** The picture of an artist, album, …: its own, or that of one of its songs. */
function groupPicture(kind, name, songs, large) {
  const what = `${kind}/${kind === "playlist" ? name : name.toLowerCase()}`, own = (lib.own || {})[what];
  if (own) return picture(at("/own", { what, file: own }), kind);
  if (kind === "mix" && songs.length > 3) return h("div.four", null, four(songs).map((s) => songPicture(s, large)));
  if (kind === "artist" && lib.faces.includes(name.toLowerCase())) return picture(at("/artist", { name }), "artist");
  return songs[0] ? songPicture(songs[0], large) : h("div.none", null, icon({ artist: "artist", album: "album", playlist: "playlist" }[kind] || "genre"));
}

const press = (act) => (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); act(e); } };

/** A song in a list. */
function row(s, { act, menu = true, where, line: said, time } = {}, ...more) {
  const el = h("div.row", { "data-k": s.k, role: "button", tabindex: 0, onclick: act, onkeydown: press(act) },
    songPicture(s),
    h("div", null, h("b", null, s.t), h(said ? "span.said" : "span", null, kept.has(s.k) && icon("kept"), said || s.a || "Unknown artist")),
    time && h("em", null, fmt(s.d)),
    menu && h("button", { "aria-label": `More about ${s.t}`, onclick: (e) => { e.stopPropagation(); songMenu(s, where); } }, icon("more")),
    ...more);
  if (current() && current().k === s.k) el.classList.add("now");
  if (s.gone || s.u || !line && !playable(s)) el.classList.add("gone");
  if (menu) hold(el, () => songMenu(s, where));
  return el;
}

/** Does something when a finger rests on it. */
function hold(el, act) {
  let timer = 0, done = false;
  const off = () => clearTimeout(timer);
  el.addEventListener("touchstart", () => { off(); done = false; timer = setTimeout(() => { done = true; act(); }, 480); }, { passive: true });
  for (const ev of ["touchmove", "touchcancel"]) el.addEventListener(ev, off, { passive: true });
  // Letting go isn't a tap on what has appeared under the finger.
  el.addEventListener("touchend", (e) => { off(); if (done && e.cancelable) e.preventDefault(); });
  el.addEventListener("contextmenu", (e) => { e.preventDefault(); if (!("ontouchstart" in window)) act(); });
}

function card(kind, name, songs, small) {
  return h(`button.card${kind === "artist" ? ".round" : ""}`, { onclick: () => go(`${kind}/${name}`) }, groupPicture(kind, name, songs, true), h("b", null, name), small && h("small", null, small));
}
const songCard = (list) => (s, i) => {
  const el = h("button.card", { onclick: () => playList(list, i, false) }, songPicture(s, true), h("b", null, s.t), h("small", null, s.a));
  hold(el, () => songMenu(s));
  return el;
};

const shelf = (title, r, cards) => (cards.length ? [h("h2", null, title, r && h("button", { onclick: () => go(r) }, "Show all")), h("div.shelf", null, cards)] : []);
const songList = (songs, r) => fill(h("div"), songs, (s, i) => row(s, { act: () => playList(songs, i), where: r }));
const bar = (title, ...more) => h("div.bar", null, h("button", { "aria-label": "Back", onclick: () => history.back() }, icon("back")), h("b", null, title || ""), ...more);
const empty = (title, text) => h("div.empty", null, h("b", null, title), text);

// ── The pages ───────────────────────────────────────────────────────────────

let route = "home", tab = "home";
const spots = {};
const split = (r) => { const i = r.indexOf("/"); return i < 0 ? [r, ""] : [r.slice(0, i), r.slice(i + 1)]; };

const pages = {
  home() {
    const hour = new Date().getHours();
    const hello = hour < 5 ? "Good night" : hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";
    const out = [h("h1.big", null, hello, h("button", { "aria-label": "Settings", onclick: () => go("settings") }, icon("tune")))];
    if (!lib.songs.length) return [...out, lib.v < 0 ? empty(line ? "Just a moment" : "Not connected", line ? "Your library is on its way." : "Open the player on your computer. This phone has to be in the same network: at home, or through Tailscale.") : empty("Nothing here yet", "Add songs on your computer, or look for some on YouTube in Search.")];
    const quick = (name, act, pic) => h("button", { onclick: act }, pic, h("span", null, name));
    const liked = lib.songs.filter((s) => s.h), recent = songsOf("recent");
    const lately = [];
    for (const s of recent) if (s.l && !lately.some((x) => x.l === s.l) && lib.songs.filter((o) => o.l === s.l).length > 1) lately.push(s);
    const tiles = [
      liked.length > 0 && quick("Liked songs", () => go("liked"), h("div.none", null, icon("liked"))),
      quick("Shuffle everything", () => playList(lib.songs.filter((s) => !s.u), null, true), h("div.none", null, icon("shuffle"))),
      ...lib.playlists.slice(0, 2).map(([name]) => quick(name, () => go("playlist/" + name), groupPicture("playlist", name, songsOf("playlist/" + name)))),
      ...lately.slice(0, 2).map((s) => quick(s.l, () => go("album/" + s.l), songPicture(s))),
      kept.size > 0 && quick("On this phone", () => go("kept"), h("div.none", null, icon("kept"))),
      quick("All songs", () => go("songs"), h("div.none", null, icon("genre"))),
    ].filter(Boolean).slice(0, 6);
    const artists = groups("a").map(([n, s]) => [n, s, s.reduce((x, y) => x + y.n, 0)]).sort((a, b) => b[2] - a[2]).slice(0, 12);
    const most = songsOf("most").slice(0, 12), fresh = songsOf("new").slice(0, 12);
    return [...out, h("div.quick", null, tiles),
      ...shelf("Recently played", "recent", recent.slice(0, 12).map(songCard(recent))),
      ...shelf("Made for you", null, (lib.mixes || []).map(([n, who]) => card("mix", n, songsOf("mix/" + n), who))),
      ...shelf("Your artists", "artists", artists.map(([n, s]) => card("artist", n, s))),
      ...shelf("Most played", "most", most.map(songCard(most))),
      ...shelf("New in your library", "new", fresh.map(songCard(fresh))),
      ...shelf("Playlists", "playlists", lib.playlists.map(([n, k]) => card("playlist", n, songsOf("playlist/" + n), many(k.length, "song"))))];
  },

  search() {
    const input = h("input", { type: "search", placeholder: "Songs, artists, lyrics", autocomplete: "off", autocorrect: "off", autocapitalize: "off", spellcheck: "false", enterkeyhint: "search", "aria-label": "Search", value: asked.text });
    const clear = h("button", { "aria-label": "Clear", onclick: () => { input.value = ""; find(""); input.focus(); } }, icon("close"));
    const box = h("div", { id: "found" });
    input.addEventListener("input", () => find(input.value));
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") { input.blur(); youtube(); } });
    setTimeout(results);
    return [h("h1.big", null, "Search"), h("div", { id: "find" }, icon("search"), input, clear), box];
  },

  library() {
    const place = (name, icon_, r, n) => h("button.set", { onclick: () => go(r) }, icon(icon_), h("div", null, name), h("span", null, String(n)), icon("forth"));
    const fresh = songsOf("new").slice(0, 24);
    return [h("h1.big", null, "Library"),
      h("div", null, place("Songs", "genre", "songs", lib.songs.length), place("Artists", "artist", "artists", groups("a").length), place("Albums", "album", "albums", groups("l").length),
        place("Playlists", "playlist", "playlists", lib.playlists.length), place("Genres", "library", "genres", groups("g").length), place("Liked songs", "liked", "liked", lib.songs.filter((s) => s.h).length), place("On this phone", "kept", "kept", kept.size)),
      ...(fresh.length ? [h("h2", null, "Recently added"), h("div.grid", null, fresh.map(songCard(fresh)))] : [])];
  },

  songs() {
    const now = store.get("sort", "title"), list = songsOf("songs");
    const chip = (name, text) => h(`button${now === name ? ".on" : ""}`, { onclick: () => { store.set("sort", name); render(); } }, text);
    return [bar(), h("h1.big", null, "Songs"), h("div.chips", null, chip("title", "A–Z"), chip("artist", "Artist"), chip("added", "Newest"), chip("played", "Most played")), start(list, "songs"), songList(list, "songs")];
  },
  artists: () => [bar(), h("h1.big", null, "Artists"), grid("artist", groups("a"))],
  albums: () => [bar(), h("h1.big", null, "Albums"), grid("album", groups("l"), (s) => (s.every((x) => x.a === s[0].a) ? s[0].a : "Various artists"))],
  genres: () => [bar(), h("h1.big", null, "Genres"), grid("genre", groups("g"), (s) => many(s.length, "song"))],
  playlists: () => [bar(), h("h1.big", null, "Playlists", h("button", { "aria-label": "New playlist", onclick: () => newPlaylist([]) }, icon("add"))),
    lib.playlists.length ? grid("playlist", lib.playlists.map(([n]) => [n, songsOf("playlist/" + n)]), (s) => many(s.length, "song")) : empty("No playlists yet", "Make one here with the plus sign, or on your computer.")],
  liked: () => plain("Liked songs", "liked", "Songs you like are gathered here."),
  recent: () => plain("Recently played", "recent", "What you listen to shows up here."),
  most: () => plain("Most played", "most", "What you listen to shows up here."),
  new: () => plain("New in your library", "new", "Nothing here yet."),
  kept: () => plain("On this phone", "kept", "Songs you keep on this phone play without your computer. Choose “Keep on this phone” in a song's menu, or the arrow on an album or playlist."),
  artist: (name) => group("artist", name),
  album: (name) => group("album", name),
  genre: (name) => group("genre", name),
  playlist: (name) => group("playlist", name),
  mix: (name) => group("mix", name),

  settings() {
    const flip = (name, title, text, on, act) => h(`button.set${on ? ".on" : ""}`, { role: "switch", "aria-checked": String(on), onclick: () => { options[name] = !on; store.set("options", options); act && act(!on); render(); } }, h("div", null, title, h("span", null, text)), h("i.switch"));
    const words_ = () => { words = { k: null, lines: [] }; if (current()) fetchWords(current()); };
    const size = (px, text) => h(`button${options.words === px ? ".on" : ""}`, { onclick: () => { options.words = px; store.set("options", options); drawWords(); render(); } }, text);
    const bytes = [...kept.values()].reduce((a, k) => a + k.bytes, 0);
    const installed = matchMedia("(display-mode: standalone)").matches || navigator.standalone;
    const apple = /iPhone|iPad|Macintosh/.test(navigator.userAgent) && "ontouchend" in document;
    return [bar(), h("h1.big", null, "Settings"),
      h("h2", null, "Lyrics"),
      flip("above", "Readings above the words", "Furigana for Japanese, pinyin for Chinese", extra("above"), words_),
      flip("read", "Spelled in our letters", "Romaji, romaja, pinyin and others below each line", extra("read"), words_),
      flip("translate", "Translation", "Below each line, in your computer's language", extra("translate"), words_),
      h("div.chips", { style: "padding-top:8px" }, size(19, "Small"), size(24, "Medium"), size(30, "Large")),
      h("h2", null, "Playing"),
      flip("goOn", "Go on by itself", "When the queue ends, songs like the last ones follow", options.goOn),
      h("h2", null, "On this phone"),
      flip("keepLiked", "Keep my liked songs", "They are fetched whenever your computer is near", options.keepLiked, (on) => on && keep(lib.songs.filter((s) => s.h))),
      h("div.set", null, h("div", null, kept.size ? `${many(kept.size, "song")}, ${Math.round(bytes / 1e6)} MB` : "No songs yet", h("span", null, isSecureContext ? "They play without a connection." : "They play without a connection as long as this page stays open. To open it anywhere, turn on https for it: see the phone settings on your computer."))),
      kept.size > 0 && h("button.wide", { onclick: () => sure(`Take ${many(kept.size, "song")} off this phone?`, "They stay on your computer.", "Take them off", () => letGo([...kept.keys()])) }, "Take them all off"),
      !installed && h("h2", null, "Make it an app"),
      !installed && h("div.empty", { style: "padding:0 18px;text-align:left" }, apple ? "In Safari, tap the Share button, then “Add to Home Screen”. It opens like any other app then, without the browser around it." : "Open the browser's menu and choose “Add to Home screen”. It opens like any other app then."),
    ].filter(Boolean);
  },
};

const grid = (kind, list, small) => fill(h("div.grid"), list, ([name, songs]) => card(kind, name, songs, small && small(songs)));

/** Play, shuffle, keep. */
function start(songs, r) {
  if (!songs.length) return h("div");
  const all = songs.every((s) => kept.has(s.k));
  return h("div", { style: "padding:0 18px 12px;display:grid;place-items:center" }, h("div.go", { style: "margin:0" },
    h("button.main", { onclick: () => playList(songs, 0, false) }, icon("play"), "Play"),
    h("button", { onclick: () => playList(songs.filter((s) => !s.u), null, true) }, icon("shuffle"), "Shuffle"),
    r !== "kept" && h(`button.small${all ? ".on" : ""}`, { "aria-label": "Keep on this phone", onclick: () => (all ? toast("All of it is on this phone") : keep(songs)) }, icon(all ? "kept" : "keep"))));
}

function plain(title, r, none) {
  const songs = songsOf(r);
  return songs.length ? [bar(), h("h1.big", null, title), start(songs, r), songList(songs, r)] : [bar(), h("h1.big", null, title), empty("Nothing here yet", none)];
}

function group(kind, name) {
  const r = `${kind}/${name}`, songs = songsOf(r);
  const menu = h("button", { "aria-label": "More", onclick: () => groupMenu(kind, name, songs) }, icon("more"));
  if (!songs.length) return [bar("", kind === "playlist" && menu), h("h1.big", null, name), empty("Nothing here", kind === "playlist" ? "Add songs with “Add to a playlist” in their menu." : "Its songs aren't in your library any more.")];
  const albums = kind === "artist" ? groups("l").filter(([, s]) => s.some((x) => same(x.a, name))) : [];
  const by = kind === "album" && (songs.every((s) => s.a === songs[0].a) ? h("button", { onclick: () => go("artist/" + songs[0].a) }, songs[0].a) : "Various artists");
  return [bar("", menu),
    h(`div.head${kind === "artist" ? ".round" : ""}`, null, groupPicture(kind, name, songs, true), h("h1", null, name), by && h("p", null, by), h("p", null, `${many(songs.length, "song")} · ${long(sum(songs))}`)),
    start(songs, r), songList(songs, r),
    ...shelf("Albums", null, albums.map(([n, s]) => card("album", n, s, many(s.length, "song"))))];
}

function render(fresh) {
  const page = $("page"), [kind, name] = split(route), spot = fresh ? spots[route] || 0 : page.scrollTop;
  // What is being typed stays.
  if (!fresh && kind === "search") return results();
  page.replaceChildren(...(pages[kind] || pages.home)(name));
  page.classList.remove("new");
  if (fresh) { void page.offsetWidth; page.classList.add("new"); }
  document.querySelectorAll("#tabs button").forEach((b) => b.classList.toggle("on", b.dataset.tab === tab));
  const list = [...page.children].find((c) => c.more);
  while (list && page.scrollHeight < spot + page.clientHeight && list.more());
  page.scrollTop = spot;
}

// Every page, the player and each menu is a step that "back" undoes.
const state = () => history.state || {};
function go(r, newTab) {
  spots[route] = $("page").scrollTop;
  delete spots[r];
  const next = { r, tab: newTab || tab };
  if (state().player || state().sheet) history.replaceState(next, ""); else history.pushState(next, "");
  arrive();
}
function arrive() {
  const st = state();
  $("sheet").classList.toggle("open", !!st.sheet);
  $("shade").classList.toggle("open", !!st.sheet);
  $("sheet").inert = !st.sheet;
  const was = $("player").classList.contains("open");
  $("player").classList.toggle("open", !!st.player);
  $("player").inert = !st.player;
  if (st.player && !was) { progress(); sung = -1; follow(); if ($("player").dataset.view === "queue") upnext(); }
  if ((st.r || "home") !== route || st.tab !== tab || !$("page").firstChild) {
    route = st.r || "home";
    tab = st.tab || "home";
    render(true);
  }
}
addEventListener("popstate", () => { spots[route] = $("page").scrollTop; arrive(); });

const open = () => { if (current() && !state().player) { history.pushState({ r: route, tab, player: true }, ""); arrive(); } };
const shut = () => { if (state().player || state().sheet) history.back(); };

// ── Finding ─────────────────────────────────────────────────────────────────

const asked = { text: "", found: null, tube: null, n: 0 };
let soon = 0;
function find(text) {
  asked.text = text;
  asked.tube = null;
  clearTimeout(soon);
  if (!text.trim()) { asked.found = null; return results(); }
  soon = setTimeout(async () => {
    const mine = ++asked.n, name = (list, f) => list.filter(f);
    let found;
    try { found = await ask("/api/search", { q: text }); } catch {
      // Without the computer: what this phone can do by itself.
      const words = fold(text).split(/\s+/).filter(Boolean), fits = (...t) => words.every((w) => fold(t.join(" ")).includes(w));
      found = { songs: name(lib.songs, (s) => fits(s.t, s.a, s.l)).map((s) => s.k), lines: [], artists: groups("a").map(([n]) => n).filter((n) => fits(n)), albums: groups("l").map(([n]) => n).filter((n) => fits(n)) };
    }
    if (mine !== asked.n) return;
    asked.found = found;
    $("page").scrollTop = 0;
    results();
  }, 130);
}

async function youtube() {
  if (!asked.text.trim()) return;
  if (!line) return toast("Your computer can't be reached");
  const mine = asked.text;
  asked.tube = { waiting: true };
  results();
  const found = await ask("/api/youtube", { q: mine }).catch(() => ({ error: "Your computer can't be reached" }));
  if (asked.text !== mine) return;
  asked.tube = found;
  results();
}

function results() {
  const box = $("found");
  if (!box) return;
  const { text, found, tube } = asked;
  if (!text.trim()) {
    const genres = groups("g").sort((a, b) => b[1].length - a[1].length);
    return box.replaceChildren(...(genres.length ? [h("h2", { style: "padding-top:8px" }, "By genre"), grid("genre", genres, (s) => many(s.length, "song"))] : [empty("Find something", "By title, artist or a line of the lyrics. Japanese songs are found by their romaji too.")]));
  }
  if (!found) return;
  const songs = found.songs.map((k) => byKey.get(k)).filter(Boolean), lines = found.lines.filter(([k]) => byKey.has(k) && !found.songs.includes(k));
  const of = (kind, short, names) => groups(short).filter(([n]) => names.some((x) => same(x, n))).map(([n, s]) => card(kind, n, s));
  const top = h("div"), few = asked.all ? songs : songs.slice(0, 6);
  top.append(...few.map((s, i) => row(s, { act: () => playList(songs, i, false) })));
  const parts = [
    songs.length > 0 && h("h2", { style: "padding-top:4px" }, "Songs", songs.length > 6 && !asked.all && h("button", { onclick: () => { asked.all = true; results(); asked.all = false; } }, `All ${songs.length}`)), songs.length > 0 && top,
    ...shelf("Artists", null, of("artist", "a", found.artists)), ...shelf("Albums", null, of("album", "l", found.albums)),
    lines.length > 0 && h("h2", null, "In the lyrics"), ...lines.slice(0, 20).map(([k, said]) => row(byKey.get(k), { act: () => playList([byKey.get(k)], 0, false), line: `“${said}”` })),
    !tube && !songs.length && !lines.length && !found.artists.length && !found.albums.length && empty("Not in your library", "Maybe YouTube has it."),
  ];
  if (!line) { /* YouTube is asked by the computer. */ }
  else if (!tube) parts.push(h("button.wide.main", { onclick: youtube }, icon("search"), "Look on YouTube"));
  else if (tube.waiting) parts.push(h("h2", null, "On YouTube"), h("div.empty", null, "Looking…"));
  else if (tube.error) parts.push(h("h2", null, "On YouTube"), h("div.empty", null, tube.error));
  else {
    parts.push(h("h2", null, "On YouTube"));
    const list = tube.songs;
    parts.push(...(list.length ? list.map((s) => row(s, { act: () => playList([s], 0, false), time: true })) : [h("div.empty", null, "Nothing found")]));
  }
  box.replaceChildren(...parts.filter(Boolean));
}

// ── Menus ───────────────────────────────────────────────────────────────────

let after = null;
function sheet(...parts) {
  $("toast").classList.remove("open");
  $("sheet").replaceChildren(...parts.flat().filter(Boolean));
  $("sheet").scrollTop = 0;
  if (state().sheet) return;
  history.pushState({ ...state(), r: route, tab, sheet: true }, "");
  arrive();
}
const drop = () => { if (state().sheet) { $("sheet").classList.remove("open"); $("shade").classList.remove("open"); history.back(); } };

/** One thing to choose. What it does comes after the menu is gone, unless it leads elsewhere (`stay`). */
function item(icon_, text, act, { on, bad, small, stay } = {}) {
  return h(`button.item${on ? ".on" : ""}${bad ? ".bad" : ""}`, { onclick: () => { if (!stay) { after = act; drop(); } else act(); } }, icon(icon_), h("span", null, text, small && h("small", null, small)), on && icon("check"));
}
addEventListener("popstate", () => { if (after && !state().sheet) { const act = after; after = null; act(); } });

const about = (s) => h("div.row", null, songPicture(s), h("div", null, h("b", null, s.t), h("span", null, [s.a, s.l].filter(Boolean).join(" · "))));

function songMenu(s, where) {
  s = byKey.get(s.k) || s;
  const [kind, name] = split(where || "");
  sheet(about(s), h("hr"),
    item("soon", "Play next", () => enqueue([s], true)),
    item("queue", "Add to the queue", () => enqueue([s])),
    line && item("radio", "Songs like this", () => radio(s)),
    s.yt ? item("add", "Add to your library", () => add(s)) : [
      item(s.h ? "liked" : "like", s.h ? "Don't like it any more" : "Like", () => like(s), { on: s.h }),
      item("playlist", "Add to a playlist", () => choosePlaylist([s]), { stay: true }),
      kind === "playlist" && item("close", "Take out of this playlist", () => changePlaylist(name, "remove", [s])),
      item("block", s.u ? "Play this again" : "Don't play this", () => unwanted(s)),
      kept.has(s.k) ? item("delete", "Take off this phone", () => letGo([s.k])) : item("keep", "Keep on this phone", () => keep([s])),
    ],
    s.a && !s.yt && kind !== "artist" && item("artist", "Go to the artist", () => go("artist/" + s.a), { stay: true }),
    s.l && !s.yt && kind !== "album" && item("album", "Go to the album", () => go("album/" + s.l), { stay: true }),
    line && item(away ? "phone" : "computer", away ? "Play on this phone" : "Play on your computer", () => elsewhere(s)));
}

/** One song on the other device, which plays from then on. */
async function elsewhere(s) {
  if (away) { away = false; drawn = null; tell("/cmd", { c: "pause" }); return playList([s], 0, false); }
  count();
  wants = false;
  audio.pause();
  away = true;
  drawn = null;
  await playList([s], 0, false);
  show();
}

async function radio(s) {
  toast("Looking for songs that go with it…", true);
  const found = await ask(`/api/radio/${s.k}`).catch(() => ({ error: "Your computer can't be reached" }));
  if (found.error || !found.songs.length) return toast(found.error || "Nothing found");
  const list = found.songs.map((x) => byKey.get(x.k) || x);
  $("toast").classList.remove("open");
  if (current() && current().k === s.k && !away) {
    q.list = [...q.list.slice(0, q.at + 1), ...list.filter((x) => x.k !== s.k)];
    q.plain = q.list.slice();
    remember();
    toast(`${many(list.length, "song")} up next`);
    if ($("player").dataset.view === "queue") upnext();
  } else playList(list[0] && list[0].k === s.k ? list : [s, ...list], 0, false);
}

function groupMenu(kind, name, songs) {
  sheet(h("h2", null, name),
    songs.length > 0 && [item("soon", "Play next", () => enqueue(songs, true)), item("queue", "Add to the queue", () => enqueue(songs)),
      kind !== "playlist" && item("playlist", "Add to a playlist", () => choosePlaylist(songs), { stay: true }),
      songs.every((s) => kept.has(s.k)) ? item("delete", "Take off this phone", () => letGo(songs.map((s) => s.k))) : item("keep", "Keep on this phone", () => keep(songs))],
    kind === "playlist" && [item("tune", "Rename", () => typed("Rename the playlist", name, "Rename", (to) => { changePlaylist(name, "rename", [], to); }), { stay: true }),
      item("delete", "Delete the playlist", () => sure(`Delete ${name}?`, "Its songs stay in your library.", "Delete", () => changePlaylist(name, "delete", [])), { bad: true, stay: true })]);
}

function choosePlaylist(songs) {
  sheet(h("h2", null, "Add to a playlist"), item("add", "New playlist", () => newPlaylist(songs), { stay: true }),
    lib.playlists.map(([name, keys]) => item("playlist", name, () => changePlaylist(name, "add", songs), { small: many(keys.length, "song") })));
}
const newPlaylist = (songs) => typed("New playlist", "", "Make it", (name) => changePlaylist(name, "new", songs));

function changePlaylist(name, what, songs, to) {
  const keys = songs.map((s) => s.k), list = lib.playlists.find(([n]) => n === name);
  if (what === "new" && list) return toast("There is one with this name already");
  if (what === "rename" && (to === name || lib.playlists.some(([n]) => n === to))) return to === name || toast("There is one with this name already");
  later("/api/playlist", { name, do: what, ...(to ? { to } : {}) }, { songs: keys });
  // Shown at once; the computer's answer follows.
  if (what === "new") lib.playlists.push([name, keys]);
  if (what === "add") { const fresh = keys.filter((k) => !list[1].includes(k)); list[1].push(...fresh); toast(fresh.length ? `Added to ${name}` : `Already in ${name}`); }
  if (what === "remove") list[1] = list[1].filter((k) => !keys.includes(k));
  if (what === "rename") { list[0] = to; if (route === "playlist/" + name) { route = "playlist/" + to; history.replaceState({ ...state(), r: route }, ""); } }
  if (what === "delete") { lib.playlists = lib.playlists.filter((p) => p !== list); if (route === "playlist/" + name) return history.back(); }
  if (what === "new") toast(`${name} is ready`);
  lib.playlists.sort(([a], [b]) => order(a, b));
  render();
}

/** Asks for a name. */
function typed(title, value, go_, act) {
  const input = h("input", { value, maxlength: 80, autocomplete: "off", "aria-label": title });
  const done = (e) => { e.preventDefault(); const name = input.value.trim(); if (name) { input.blur(); after = () => act(name); drop(); } };
  sheet(h("h2", null, title), h("form", { onsubmit: done }, input, h("button", null, go_)));
  input.focus();
}
/** Asks before something is gone. */
const sure = (title, text, yes, act) => sheet(h("h2", null, title), h("p", null, text), item("delete", yes, act, { bad: true }), item("close", "Cancel", () => {}));

// ── What the buttons do ─────────────────────────────────────────────────────

function slider(el, get, moved, done) {
  const to = (e) => { const r = el.getBoundingClientRect(); return Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)); };
  el.addEventListener("pointerdown", (e) => {
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    el.classList.add("held");
    const off = new AbortController();
    const step_ = (e) => { el.style.setProperty("--p", to(e)); moved(to(e)); };
    const end = (e) => { off.abort(); el.classList.remove("held"); done(e.type === "pointercancel" ? get() : to(e)); };
    step_(e);
    el.addEventListener("pointermove", step_, { signal: off.signal });
    el.addEventListener("pointerup", end, { signal: off.signal });
    el.addEventListener("pointercancel", end, { signal: off.signal });
  });
  el.addEventListener("keydown", (e) => { const by = { ArrowLeft: -0.02, ArrowRight: 0.02 }[e.key]; if (by) { e.preventDefault(); done(Math.max(0, Math.min(1, get() + by))); } });
}
slider($("seek"), () => position() / (duration() || 1), (p) => { held = true; $("pos").textContent = fmt(p * duration()); $("left").textContent = "-" + fmt((1 - p) * duration()); }, (p) => { held = false; seek(p * duration()); });
let spoke = 0;
const volume = (v) => { here.volume = v; tell("/cmd", { c: "volume", v: v.toFixed(2) }); };
slider($("volume"), () => here.volume, (v) => { if (Date.now() - spoke > 150) { spoke = Date.now(); volume(v); } }, (v) => { volume(v); $("volume").style.setProperty("--p", v); });

function view(name) {
  const p = $("player");
  p.dataset.view = p.dataset.view === name ? "cover" : name;
  $("showlyrics").classList.toggle("on", p.dataset.view === "lyrics");
  $("showqueue").classList.toggle("on", p.dataset.view === "queue");
  store.set("view", p.dataset.view);
  sung = -1;
  if (p.dataset.view === "queue") upnext();
  follow();
}

$("miniopen").onclick = open;
$("close").onclick = shut;
$("miniplay").onclick = $("play").onclick = toggle;
$("mininext").onclick = $("next").onclick = () => step(1);
$("prev").onclick = () => step(-1);
$("showlyrics").onclick = () => view("lyrics");
$("showqueue").onclick = () => view("queue");
$("tiny").onclick = () => view($("player").dataset.view);
$("like").onclick = () => { const s = current(); if (s) like(byKey.get(s.k) || s); };
$("songmenu").onclick = () => current() && songMenu(current());
$("artist").onclick = () => { const s = current(); if (s && !s.yt && s.a) go("artist/" + s.a); };
$("shade").onclick = drop;
$("shuffle").onclick = () => {
  const now = q.list[q.at];
  q.shuffle = !q.shuffle;
  if (q.shuffle) { q.list = [now, ...mixed(q.plain.filter((s) => s.k !== now.k && !s.u), now)]; q.at = 0; }
  else { q.list = q.plain.slice(); q.at = Math.max(0, placeOf(q.list, now)); }
  toast(q.shuffle ? "Shuffled" : "In order again");
  remember();
  show();
  if ($("player").dataset.view === "queue") upnext();
};
$("repeat").onclick = () => {
  q.repeat = { off: "all", all: "one", one: "off" }[q.repeat];
  toast({ off: "Not repeated", all: "The list is repeated", one: "This song is repeated" }[q.repeat]);
  remember();
  show();
};
$("device").onclick = $("where").onclick = () => sheet(h("h2", null, "Where to play"),
  item("phone", "This phone", () => playOn(false), { on: !away }),
  item("computer", "Your computer", () => playOn(true), { on: away, small: !line ? "Can't be reached" : here.song ? `${here.playing ? "Plays" : "Paused at"} ${here.song.t}` : "Quiet at the moment" }));
$("sleep").onclick = () => {
  const set = (min) => () => {
    if (away) return tell("/cmd", { c: "sleep", m: min }).then((ok) => ok && toast(min ? "Your computer will stop by itself" : "No sleep timer"));
    sleep.song = min < 0;
    sleep.end = min > 0 ? Date.now() + min * 60000 : 0;
    toast(min < 0 ? "Stops after this song" : min ? `Stops in ${min} minutes` : "No sleep timer");
    progress();
  };
  sheet(h("h2", null, "Stop the music"), [15, 30, 45, 60, 90].map((m) => item("sleep", `In ${m} minutes`, set(m))), item("sleep", "After this song", set(-1), { on: sleep.song }), (away || sleep.song || sleep.end > 0) && item("close", "Don't stop", set(0)));
};
document.querySelectorAll("#tabs button").forEach((b) => {
  b.onclick = () => {
    const name = b.dataset.tab;
    if (route === name) {
      $("page").scrollTo({ top: 0, behavior: "smooth" });
      if (name === "search") $("find").querySelector("input").focus();
    } else go(name, name);
  };
});
$("page").addEventListener("scroll", () => { if (document.activeElement && document.activeElement.type === "search") document.activeElement.blur(); }, { passive: true });

// Down closes the player, sideways goes to another song.
{
  const p = $("player");
  let x = 0, y = 0, way = null;
  const from_ = (e) => { if (e.target.closest(".slider, #words, #upnext, #controls, footer")) return void (way = "none"); [x, y] = [e.touches[0].clientX, e.touches[0].clientY]; way = null; };
  p.addEventListener("touchstart", from_, { passive: true });
  p.addEventListener("touchmove", (e) => {
    if (way === "none" || e.touches.length > 1) return;
    const dx = e.touches[0].clientX - x, dy = e.touches[0].clientY - y;
    if (!way && Math.hypot(dx, dy) > 8) way = Math.abs(dx) > Math.abs(dy) ? "side" : dy > 0 ? "down" : "none";
    if (way === "down") { p.classList.add("held"); p.style.transform = `translateY(${Math.max(0, dy)}px)`; }
    if (way === "side") $("cover").style.transform = `translateX(${dx * 0.6}px)`;
  }, { passive: true });
  p.addEventListener("touchend", (e) => {
    const dx = e.changedTouches[0].clientX - x, dy = e.changedTouches[0].clientY - y;
    p.classList.remove("held");
    p.style.transform = "";
    $("cover").style.transform = "";
    if (way === "down" && dy > 110) shut();
    if (way === "side" && Math.abs(dx) > 70) step(dx < 0 ? 1 : -1);
    way = "none";
  });
}

// With a keyboard.
addEventListener("keydown", (e) => {
  if (e.target.matches("input") || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.key === " " && !e.target.closest("button, [role=button]")) { e.preventDefault(); toggle(); }
  if (e.key === "Escape") { state().sheet ? drop() : shut(); }
});

// ── Start ───────────────────────────────────────────────────────────────────

(async () => {
  history.replaceState({ r: "home", tab: "home" }, "");
  await table(["kept"], "readonly", (t) => {
    const all = t("kept").openCursor();
    all.onsuccess = () => { const c = all.result; if (c) { kept.set(c.key, c.value); c.continue(); } };
  }).catch(() => {});
  const last = store.get("queue", null);
  if (last && last.list && last.list.length) { Object.assign(q, last); from = store.get("place", 0); }
  const known = await read("misc", "library");
  if (known) take({ ...known, v: -2 });
  else take({});
  const seen = store.get("view", "cover");
  if (seen !== "cover") view(seen);
  face($("repeat"), "repeat");
  arrive();
  show();
  connect();
  note();
  if (window.isSecureContext && "serviceWorker" in navigator) navigator.serviceWorker.register("/worker.js").catch(() => {});
})();
