// Autoactualizador. PC: electron-updater (proceso principal). Android: GitHub Releases + instalador del sistema.
import { el, sheet, toast, $ } from './dom.js';
import { Emitter, isNewer, escapeHtml as esc } from '../core/util.js';

export const REPO = 'IkerPlays/Iker-s-Music-Player';

export class Updates extends Emitter {
  constructor(platform, settings) {
    super();
    this.platform = platform;
    this.settings = settings;
    this.current = '';
    this.message = '';
    this.manual = false;
  }

  async init() {
    const up = this.platform.updater;
    if (!up) return this.#say('Sin actualizaciones en el navegador');
    this.current = await up.version();
    this.#say('');
    up.on?.((s) => this.#desktop(s));
    up.onProgress?.((p) => this.#say(`Descargando ${p.percent}%`));
    if (this.settings.get('autoUpdate')) setTimeout(() => this.check(false), 3000);
    setInterval(() => { if (this.settings.get('autoUpdate')) this.check(false); }, 4 * 3600 * 1000);
  }

  #say(message) { this.message = message; this.emit('status'); }

  async check(manual) {
    const up = this.platform.updater;
    if (!up) return;
    this.manual = manual;
    this.#say('Buscando…');
    if (this.platform.name === 'desktop') return up.check();
    try {
      const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers: { Accept: 'application/vnd.github+json' } });
      if (res.status === 404) return this.#none();
      if (!res.ok) throw new Error(res.status);
      const rel = await res.json();
      const apk = rel.assets?.find((a) => a.name.endsWith('.apk'));
      if (!apk || !isNewer(rel.tag_name, this.current)) return this.#none();
      this.#say(`Hay una versión nueva: ${rel.tag_name}`);
      this.#banner(`Versión ${rel.tag_name} disponible`, 'Actualizar', () => this.#install(apk, rel));
    } catch {
      this.#say('No se pudo comprobar');
      if (manual) toast('No se pudo comprobar. Revisa internet.');
    }
  }

  #none() {
    this.#say('Estás al día');
    if (this.manual) toast('Ya tienes la última versión');
  }

  #install(apk, rel) {
    sheet(`Novedades de ${rel.tag_name}`, (body, close) => {
      body.append(el(`<p style="white-space:pre-wrap">${esc(rel.body || '')}</p>`));
      const row = el('<div class="row-end"><button class="btn primary">Descargar e instalar</button></div>');
      row.firstElementChild.onclick = () => close(async () => {
        try {
          const r = await this.platform.updater.download(apk.browser_download_url, apk.size);
          if (r?.needsPermission) toast('Permite instalar apps y vuelve a pulsar «Actualizar»');
          else this.#say('Confirma la instalación');
        } catch (e) {
          this.#say(e.message || 'Error al actualizar');
          toast(e.message || 'Error al actualizar');
        }
      });
      body.append(row);
    });
  }

  #desktop(s) {
    if (s.state === 'none') this.#none();
    if (s.state === 'available') this.#say(`Descargando ${s.version}…`);
    if (s.state === 'downloading') this.#say(`Descargando ${s.percent}%`);
    if (s.state === 'unsupported') this.#say(s.message);
    if (s.state === 'error') { this.#say('No se pudo comprobar'); if (this.manual) toast('No se pudo comprobar la actualización'); }
    if (s.state === 'ready') {
      this.#say(`Versión ${s.version} lista`);
      this.#banner(`Versión ${s.version} descargada`, 'Reiniciar y actualizar', () => this.platform.updater.install());
    }
  }

  #banner(text, action, run) {
    $('#update-banner')?.remove();
    const b = el(`<div class="banner" id="update-banner"><span>${esc(text)}</span><button class="btn primary">${esc(action)}</button><button class="btn">Luego</button></div>`);
    const [go, later] = b.querySelectorAll('button');
    go.onclick = run;
    later.onclick = () => b.remove();
    $('#banners').append(b);
  }
}
