// SPDX-License-Identifier: GPL-3.0-or-later
// Keeps the guest page, so that the app on the home screen starts without network. The network
// comes first: an old page would not understand the link of a newer program.
'use strict';

const CACHE = 'amsel';
const FILES = ['./', 'manifest.webmanifest']; // Icons are kept by the phone itself.
const PATHS = new Map(FILES.map(file => [new URL(file, registration.scope).pathname, file]));
PATHS.set(new URL('index.html', registration.scope).pathname, './');
// With a copy at hand a silent network is not waited for any longer than this.
const PATIENCE = 3000;

addEventListener('install', event => {
  // What the browser has just loaded is not fetched a second time.
  const files = FILES.map(file => new Request(file, { cache: 'force-cache' }));
  event.waitUntil(caches.open(CACHE).then(cache => cache.addAll(files)).then(() => skipWaiting()));
});
addEventListener('activate', event => event.waitUntil(clients.claim()));

addEventListener('fetch', event => {
  const { origin, pathname } = new URL(event.request.url);
  const file = PATHS.get(pathname);
  if (event.request.method === 'GET' && origin === location.origin && file) event.respondWith(answer(event, file));
});

async function answer(event, file) {
  const cache = await caches.open(CACHE);
  const kept = await cache.match(file);
  const patience = new AbortController();
  const timer = kept && setTimeout(() => patience.abort(), PATIENCE);
  try {
    const fresh = await fetch(event.request, { signal: patience.signal });
    if (!fresh.ok) return kept ?? fresh;
    event.waitUntil(cache.put(file, fresh.clone()));
    return fresh;
  } catch (error) {
    if (kept) return kept;
    throw error;
  } finally {
    clearTimeout(timer); // Only the answer is timed, not its body.
  }
}
