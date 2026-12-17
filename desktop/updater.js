// Autoactualizador desde GitHub Releases (instalador de Windows y AppImage de Linux).
const { app } = require('electron');

function createUpdater(send) {
  let autoUpdater = null;
  const unsupported = !app.isPackaged ? 'Solo en la app instalada'
    : process.platform === 'linux' && !process.env.APPIMAGE ? 'Actualiza instalando el nuevo paquete'
    : process.platform === 'win32' && process.env.PORTABLE_EXECUTABLE_DIR ? 'La versión portable no se actualiza sola'
    : process.platform === 'darwin' ? 'No disponible en macOS' : null;

  if (!unsupported) {
    ({ autoUpdater } = require('electron-updater'));
    autoUpdater.autoDownload = true;
    autoUpdater.autoInstallOnAppQuit = true;
    autoUpdater.on('update-available', (i) => send({ state: 'available', version: i.version }));
    autoUpdater.on('update-not-available', () => send({ state: 'none' }));
    autoUpdater.on('download-progress', (p) => send({ state: 'downloading', percent: Math.round(p.percent) }));
    autoUpdater.on('update-downloaded', (i) => send({ state: 'ready', version: i.version }));
    autoUpdater.on('error', (e) => send({ state: 'error', message: String(e?.message || e) }));
  }

  return {
    check() {
      if (!autoUpdater) return send({ state: 'unsupported', message: unsupported });
      autoUpdater.checkForUpdates().catch(() => { /* ya llega por el evento error */ });
    },
    install() { autoUpdater?.quitAndInstall(false, true); },
  };
}

module.exports = { createUpdater };
