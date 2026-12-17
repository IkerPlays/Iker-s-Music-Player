package com.ikerstudio.musicplayer;

import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import androidx.core.content.FileProvider;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.Arrays;
import java.util.Locale;

/** Descarga el APK de la última release de GitHub y abre el instalador del sistema. */
@CapacitorPlugin(name = "Updater")
public class UpdaterPlugin extends Plugin {

    private static final String PREFIX = "https://github.com/ikerplays/iker-s-music-player/releases/download/";
    private volatile boolean busy;

    @PluginMethod
    public void getVersion(PluginCall call) {
        try {
            PackageInfo info = getContext().getPackageManager().getPackageInfo(getContext().getPackageName(), 0);
            call.resolve(new JSObject().put("version", info.versionName));
        } catch (PackageManager.NameNotFoundException e) {
            call.reject(e.getMessage());
        }
    }

    @PluginMethod
    public void downloadAndInstall(PluginCall call) {
        String url = call.getString("url", "");
        long size = call.getData().optLong("size", 0);
        if (!url.toLowerCase(Locale.ROOT).startsWith(PREFIX)) {
            call.reject("Dirección de actualización no válida");
            return;
        }
        if (!getContext().getPackageManager().canRequestPackageInstalls()) {
            getActivity().startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:" + getContext().getPackageName())));
            call.resolve(new JSObject().put("needsPermission", true));
            return;
        }
        if (busy) {
            call.reject("La descarga ya está en marcha");
            return;
        }
        busy = true;
        new Thread(() -> {
            try {
                File apk = download(url, size);
                if (!sameSignature(apk)) {
                    call.reject("La versión nueva está firmada con otra clave: desinstala la app e instálala de nuevo");
                    return;
                }
                Uri uri = FileProvider.getUriForFile(getContext(), getContext().getPackageName() + ".fileprovider", apk);
                Intent intent = new Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, "application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
                getContext().startActivity(intent);
                call.resolve(new JSObject());
            } catch (Exception e) {
                call.reject("No se pudo descargar la actualización");
            } finally {
                busy = false;
            }
        }).start();
    }

    private File download(String url, long size) throws Exception {
        File dir = new File(getContext().getCacheDir(), "updates");
        if (!dir.isDirectory() && !dir.mkdirs()) throw new IllegalStateException("sin caché");
        File file = new File(dir, "update.apk");
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(20000);
        connection.setReadTimeout(30000);
        connection.setRequestProperty("User-Agent", "IkersMusicPlayer");
        try (InputStream in = connection.getInputStream(); OutputStream out = new FileOutputStream(file)) {
            long total = size > 0 ? size : connection.getContentLengthLong();
            byte[] buffer = new byte[65536];
            long done = 0;
            int shown = -1;
            int n;
            while ((n = in.read(buffer)) > 0) {
                out.write(buffer, 0, n);
                done += n;
                int percent = total > 0 ? (int) (done * 100 / total) : 0;
                if (percent != shown) {
                    shown = percent;
                    notifyListeners("progress", new JSObject().put("percent", percent));
                }
            }
            if (size > 0 && done != size) throw new IllegalStateException("descarga incompleta");
        } finally {
            connection.disconnect();
        }
        return file;
    }

    /** Evita un error confuso del instalador si la firma no coincide. */
    @SuppressWarnings("deprecation")
    private boolean sameSignature(File apk) throws PackageManager.NameNotFoundException {
        if (Build.VERSION.SDK_INT < 28) return true;
        PackageManager pm = getContext().getPackageManager();
        PackageInfo next = pm.getPackageArchiveInfo(apk.getPath(), PackageManager.GET_SIGNING_CERTIFICATES);
        PackageInfo current = pm.getPackageInfo(getContext().getPackageName(), PackageManager.GET_SIGNING_CERTIFICATES);
        if (next == null || next.signingInfo == null || current.signingInfo == null) return true;
        Signature[] a = next.signingInfo.getApkContentsSigners();
        Signature[] b = current.signingInfo.getApkContentsSigners();
        return a == null || b == null || Arrays.equals(a, b);
    }
}
