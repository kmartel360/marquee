(function () {
  try {
    var raw = localStorage.getItem('marquee.appearance');
    if (!raw) return;
    var parsed = JSON.parse(raw);
    var root = document.documentElement;
    var mode = parsed.colorMode;
    var dark =
      mode === 'dark' ||
      (mode === 'system' &&
        window.matchMedia &&
        window.matchMedia('(prefers-color-scheme: dark)').matches);
    if (mode === 'light' || mode === 'system' || mode === 'dark') {
      root.classList.toggle('dark', !!dark);
      var meta = document.querySelector('meta[name="color-scheme"]');
      if (meta) meta.setAttribute('content', dark ? 'dark' : 'light');
    }
    if (parsed.theme && parsed.theme !== 'neutral') {
      root.setAttribute('data-theme', parsed.theme);
    }
    var radii = { sharp: '0.125rem', compact: '0.25rem', standard: '0.5rem', rounded: '0.75rem' };
    if (parsed.radius && radii[parsed.radius]) {
      root.style.setProperty('--radius', radii[parsed.radius]);
    }
  } catch (e) {
    // ignore storage errors
  }
})();
