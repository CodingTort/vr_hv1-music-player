// Lets the app open without the computer. (Browsers allow it only over https.)
const PAGE = "page-1", PICTURES = "pictures-1";
const PICTURES_KEPT = 600;

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

/** The computer's answer, unless it takes too long. */
const within = (ms, request) => Promise.race([fetch(request), new Promise((_, no) => setTimeout(() => no(new Error("too late")), ms))]);

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  if (e.request.mode === "navigate" && url.pathname !== "/pair") e.respondWith(page(e.request));
  else if (/^\/(cover|artist|own|icon)/.test(url.pathname)) e.respondWith(picture(e.request, url));
});

async function page(request) {
  const cache = await caches.open(PAGE);
  try {
    const answer = await within(3000, request);
    // (Not the page that asks for the code, nor the terminal client's.)
    if (answer.ok && (await answer.clone().text()).includes('id="miniplay"')) await cache.put("/app", answer.clone());
    return answer;
  } catch {
    return (await cache.match("/app")) || Response.error();
  }
}

async function picture(request, url) {
  const cache = await caches.open(PICTURES), name = url.pathname + "?" + ["s", "name", "what", "v", "file"].map((p) => url.searchParams.get(p) || "").join(" ");
  const known = await cache.match(name);
  const news = fetch(request).then(async (answer) => {
    if (answer.ok) {
      await cache.put(name, answer.clone());
      const all = await cache.keys();
      if (all.length > PICTURES_KEPT) await cache.delete(all[0]);
    }
    return answer;
  });
  if (!known) return news;
  news.catch(() => {});
  return known;
}
