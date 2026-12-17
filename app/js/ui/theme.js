// Color de acento (automático según la carátula) y tema claro/oscuro.
function dominantHue(img) {
  const c = document.createElement('canvas');
  c.width = c.height = 24;
  const g = c.getContext('2d', { willReadFrequently: true });
  g.drawImage(img, 0, 0, 24, 24);
  const { data } = g.getImageData(0, 0, 24, 24);
  const bins = new Array(36).fill(0);
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i] / 255, gr = data[i + 1] / 255, b = data[i + 2] / 255;
    const max = Math.max(r, gr, b), min = Math.min(r, gr, b), d = max - min;
    if (d < 0.18 || max < 0.2) continue;
    let h = max === r ? ((gr - b) / d) % 6 : max === gr ? (b - r) / d + 2 : (r - gr) / d + 4;
    h = (h * 60 + 360) % 360;
    bins[Math.floor(h / 10)] += d;
  }
  const best = bins.indexOf(Math.max(...bins));
  return bins[best] > 1 ? best * 10 + 5 : null;
}

export function createTheme(settings, platform) {
  const root = document.documentElement;
  let artUrl = null, fallbackHue = 252;

  const setHue = (h) => root.style.setProperty('--h', String(h));
  function apply() {
    const theme = settings.get('theme');
    const dark = theme === 'auto' ? matchMedia('(prefers-color-scheme: dark)').matches : theme === 'dark';
    root.dataset.theme = dark ? 'dark' : 'light';
    platform.setTheme?.(dark);
    document.body.classList.toggle('no-anim', !settings.get('animations'));
    accent();
  }
  function accent() {
    const a = settings.get('accent');
    if (a !== 'auto') return setHue(a);
    if (!artUrl) return setHue(fallbackHue);
    const url = artUrl, img = new Image();
    img.onload = () => { if (url === artUrl && settings.get('accent') === 'auto') setHue(dominantHue(img) ?? fallbackHue); };
    img.src = url;
  }
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', apply);
  for (const k of ['theme', 'accent', 'animations']) settings.on(k, apply);
  apply();
  return { fromArt(url) { artUrl = url; accent(); } };
}
