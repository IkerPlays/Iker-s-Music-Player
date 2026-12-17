// Barras animadas. En PC usan el audio real (FFT); en Android se simulan.
export function createVisualizer(canvas, player, settings) {
  const g = canvas.getContext('2d');
  const N = 48, levels = new Float32Array(N);
  let raf = 0, data = null, color = '', frame = 0;
  function draw(t) {
    raf = requestAnimationFrame(draw);
    if (document.hidden || !canvas.offsetParent || !settings.get('visualizer')) return;
    const dpr = Math.min(devicePixelRatio || 1, 2), w = canvas.clientWidth * dpr, h = canvas.clientHeight * dpr;
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    if (frame++ % 30 === 0) color = getComputedStyle(canvas).getPropertyValue('--accent').trim() || '#99f';
    const an = player.engine.analyser?.(), playing = player.state.playing;
    if (an) { data ||= new Uint8Array(an.frequencyBinCount); an.getByteFrequencyData(data); }
    g.clearRect(0, 0, w, h);
    g.fillStyle = color;
    const step = w / N, bw = step * 0.55;
    for (let i = 0; i < N; i++) {
      const k = Math.abs(i - (N - 1) / 2) / (N / 2); // simétrico desde el centro
      let v = 0;
      if (playing && an) v = data[Math.floor(k * data.length * 0.7)] / 255;
      else if (playing) v = (0.28 + 0.24 * Math.sin(t / 190 + i * 0.7) + 0.2 * Math.sin(t / 97 + i * 1.9) + 0.15 * Math.sin(t / 411 + i * 0.3)) * (1 - k * 0.55);
      levels[i] += (Math.max(0, v) - levels[i]) * 0.3;
      const bh = Math.max(bw, levels[i] * h);
      g.globalAlpha = 0.35 + levels[i] * 0.65;
      g.beginPath();
      g.roundRect(i * step + (step - bw) / 2, (h - bh) / 2, bw, bh, bw / 2);
      g.fill();
    }
  }
  raf = requestAnimationFrame(draw);
  return () => cancelAnimationFrame(raf);
}
