import { createDesktopPlatform } from './desktop.js';
import { createAndroidPlatform } from './android.js';
import { createWebPlatform } from './web.js';

export function createPlatform() {
  if (window.ikerNative) return createDesktopPlatform(window.ikerNative);
  if (window.Capacitor?.isNativePlatform?.()) return createAndroidPlatform(window.Capacitor);
  return createWebPlatform();
}
