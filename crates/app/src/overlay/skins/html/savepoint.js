// Save Point overlay API for HTML skins. The player rewrites this file at
// start-up: import it, never edit it.
//
//   <script src="../savepoint.js"></script>
//
// Inside the player it receives the real song. Opened in a normal browser it
// plays a sample song (click the page to pause), so a skin can be designed
// without the player.
(() => {
  'use strict';
  const inPlayer = !!window.ipc;
  const listeners = { song: [], sound: [] };
  const last = { song: null, sound: null };
  let wantedFps = 0;

  function emit(kind, data) {
    last[kind] = data;
    for (const listener of listeners[kind]) listener(data);
  }

  /** on('song', fn) or on('sound', fn, { fps: 24 }). */
  function on(kind, listener, options = {}) {
    if (!listeners[kind]) throw new Error(`savepoint.on: unknown event "${kind}"`);
    listeners[kind].push(listener);
    if (last[kind]) listener(last[kind]);
    if (kind === 'sound') {
      wantedFps = Math.max(wantedFps, Math.min(30, Math.max(1, Math.round(options.fps || 24))));
      if (inPlayer) window.ipc.postMessage(`sound:${wantedFps}`);
    }
  }

  /**
   * A drawing loop that costs nothing when there is nothing to move.
   * `draw(seconds)` gets the time since the last frame and returns true to
   * be called again. When it returns false the loop stops until `wake()`.
   */
  function animate(draw, { fps = 30 } = {}) {
    const interval = 1000 / Math.min(60, Math.max(1, fps));
    let request = 0;
    let previous = 0;
    function frame(now) {
      request = 0;
      const passed = previous ? now - previous : interval;
      // Two milliseconds of slack: screens are never exactly on time.
      if (passed < interval - 2) return wake();
      previous = now;
      if (draw(Math.min(passed / 1000, 0.1))) wake();
      else previous = 0;
    }
    function wake() {
      if (!request && !document.hidden) request = requestAnimationFrame(frame);
    }
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        cancelAnimationFrame(request);
        request = previous = 0;
      } else {
        wake();
      }
    });
    wake();
    return { wake };
  }

  window.savepoint = Object.freeze({ on, animate, inPlayer });

  if (inPlayer) {
    // Called by the player.
    window.__savepoint = Object.freeze({
      song: (data) => emit('song', data),
      sound: (data) => emit('sound', data),
    });
    addEventListener('load', () => window.ipc.postMessage('ready'));
    return;
  }

  // --- Sample song for a normal browser -----------------------------------
  const LENGTH = 214;
  const cover = 'data:image/svg+xml,' + encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256">' +
    '<rect width="256" height="256" fill="#b8475a"/><path d="M0 256L256 0V256Z" fill="#e58aa0"/>' +
    '<circle cx="80" cy="80" r="40" fill="#ffe08a"/></svg>');
  const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
  let playing = !location.search.includes('paused');
  let position = 72;
  const sendSong = () => emit('song', {
    playing, title: 'Sample song title', artist: 'Sample artist', album: 'Sample album',
    cover, hasCover: true, progress: position / LENGTH, hasTime: true,
    elapsed: clock(position), duration: clock(LENGTH), remaining: `-${clock(LENGTH - position)}`,
  });
  const silence = { level: 0, bass: 0, mid: 0, treble: 0, beat: 0, bands: Array(8).fill(0) };
  const sendSound = () => {
    if (!wantedFps) return;
    if (!playing) return emit('sound', silence);
    const wave = (n) => 0.5 + 0.4 * Math.sin(position * (1.5 + n));
    const beat = Math.max(0, 1 - ((position * 2) % 1) * 2);
    emit('sound', {
      level: wave(0), bass: beat, mid: wave(1), treble: wave(2) * 0.6, beat,
      bands: Array.from({ length: 8 }, (_, n) => wave(n) * (1 - n * 0.08)),
    });
  };
  addEventListener('load', () => {
    sendSong();
    setInterval(() => { if (playing) { position = (position + 0.25) % LENGTH; sendSong(); } }, 250);
    setInterval(() => { if (playing) sendSound(); }, 42);
  });
  addEventListener('click', () => { playing = !playing; sendSong(); sendSound(); });
})();
