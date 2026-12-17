// Detección de memorias y discos USB en Windows, Linux y macOS.
const fs = require('node:fs/promises');
const path = require('node:path');
const os = require('node:os');
const { execFile } = require('node:child_process');

const run = (cmd, args) => new Promise((resolve) => execFile(cmd, args, { timeout: 20000, windowsHide: true }, (e, out) => resolve(e ? '' : out)));

// Pendrives (DriveType 2) y discos duros USB (BusType USB).
const PS = `[Console]::OutputEncoding=[Text.Encoding]::UTF8
$r=@(); Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=2' | ?{ $_.Size } | %{ $r+=[pscustomobject]@{l=$_.DeviceID.Substring(0,1);n=$_.VolumeName} }
try { Get-Disk | ?{ $_.BusType -eq 'USB' } | Get-Partition | Get-Volume | ?{ $_.DriveLetter } | %{ $r+=[pscustomobject]@{l=[string]$_.DriveLetter;n=$_.FileSystemLabel} } } catch {}
ConvertTo-Json -Compress @($r)`;

async function windowsLetters() {
  const all = 'DEFGHIJKLMNOPQRSTUVWXYZ'.split('');
  const found = await Promise.all(all.map((l) => fs.access(`${l}:\\`).then(() => l, () => null)));
  return found.filter(Boolean).join('');
}

async function windowsDrives() {
  const out = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', PS]);
  let list = [];
  try { list = [].concat(JSON.parse(out || '[]')); } catch { /* salida inesperada */ }
  const byLetter = new Map(list.map((d) => [d.l, d.n]));
  return [...byLetter].map(([l, n]) => ({ path: `${l}:\\`, name: `${n || 'USB'} (${l}:)` }));
}

async function unixDrives() {
  const roots = process.env.IKM_USB_ROOT ? [process.env.IKM_USB_ROOT]
    : process.platform === 'darwin' ? ['/Volumes']
    : [`/media/${os.userInfo().username}`, `/run/media/${os.userInfo().username}`];
  const out = [];
  for (const root of roots) {
    for (const e of await fs.readdir(root, { withFileTypes: true }).catch(() => [])) {
      if (e.isDirectory() && !e.name.startsWith('.') && e.name !== 'Macintosh HD') out.push({ path: path.join(root, e.name), name: e.name });
    }
  }
  return out;
}

/** Llama a onChange(lista) cada vez que se conecta o quita un USB. */
function watchUsb(onChange, interval = 2500) {
  let signature = null, busy = false, last = null, ticks = 0;
  async function tick() {
    if (busy) return;
    busy = true;
    try {
      let drives;
      if (process.platform === 'win32' && !process.env.IKM_USB_ROOT) {
        const letters = await windowsLetters();
        // PowerShell solo cuando cambian las letras (y de vez en cuando por si acaso).
        if (letters === signature && ++ticks % 24) return;
        signature = letters;
        drives = await windowsDrives();
      } else drives = await unixDrives();
      const key = JSON.stringify(drives);
      if (key !== last) { last = key; onChange(drives); }
    } finally { busy = false; }
  }
  tick();
  const timer = setInterval(tick, interval);
  return () => clearInterval(timer);
}

module.exports = { watchUsb };
