package com.ikerstudio.musicplayer;

import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract;
import android.provider.Settings;
import android.window.OnBackInvokedDispatcher;
import androidx.core.content.FileProvider;
import java.io.File;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import org.json.JSONArray;

/** La interfaz es nativa (Rust); esto solo hace de puente con Android. */
public class MainActivity extends NativeActivity {

    private static final int PICK_FOLDER = 1;
    private static final int PERMISSIONS = 2;

    private final ConcurrentLinkedQueue<String> events = new ConcurrentLinkedQueue<>();
    private Bridge bridge;
    private Library library;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        bridge = new Bridge(this);
        library = new Library(getApplicationContext());
        List<String> ask = new ArrayList<>();
        ask.add(Library.permission());
        if (Build.VERSION.SDK_INT >= 33) ask.add(android.Manifest.permission.POST_NOTIFICATIONS);
        // Android 8 y 9 necesitan permiso de escritura para guardar lo que se baja en la carpeta Música.
        if (Build.VERSION.SDK_INT <= 28) ask.add(android.Manifest.permission.WRITE_EXTERNAL_STORAGE);
        ask.removeIf(p -> checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED);
        if (!ask.isEmpty()) requestPermissions(ask.toArray(new String[0]), PERMISSIONS);
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT, () -> events.add("back"));
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        events.add("back");
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        if (code == PERMISSIONS) events.add("rescan");
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        if (code != PICK_FOLDER || result != RESULT_OK || data == null || data.getData() == null) return;
        Uri tree = data.getData();
        getContentResolver().takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        events.add("folder:" + tree);
    }

    @Override
    protected void onDestroy() {
        bridge.release();
        super.onDestroy();
        // La biblioteca gráfica solo puede iniciarse una vez por proceso. La música
        // vive en otro proceso, así que este se puede cerrar del todo.
        if (isFinishing()) System.exit(0);
    }

    /** Única puerta de entrada desde Rust. Puede llamarse desde cualquier hilo. */
    public String bridge(String command, String arg) {
        try {
            switch (command) {
                case "state": return bridge.state();
                case "events": {
                    JSONArray out = new JSONArray();
                    for (String e = events.poll(); e != null; e = events.poll()) out.put(e);
                    return out.toString();
                }
                case "scan": return library.scan();
                case "volumes": return library.volumes();
                case "sidecar": return library.sidecar(arg);
                case "saveAudio": return library.saveAudio(arg);
                case "open": {
                    ParcelFileDescriptor fd = getContentResolver().openFileDescriptor(Uri.parse(arg), "r");
                    return fd == null ? "" : String.valueOf(fd.detachFd());
                }
                case "folders": {
                    JSONArray out = new JSONArray();
                    for (android.content.UriPermission p : getContentResolver().getPersistedUriPermissions()) {
                        if (DocumentsContract.isTreeUri(p.getUri())) out.put(p.getUri().toString());
                    }
                    return out.toString();
                }
                case "forget":
                    getContentResolver().releasePersistableUriPermission(Uri.parse(arg), Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    return "";
                case "pickFolder":
                    runOnUiThread(() -> startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION), PICK_FOLDER));
                    return "";
                case "background":
                    runOnUiThread(() -> moveTaskToBack(true));
                    return "";
                case "install": return install(new File(arg));
                default:
                    bridge.command(command, arg);
                    return "";
            }
        } catch (Exception e) {
            return "";
        }
    }

    /** Abre el instalador del sistema. Devuelve "" si todo va bien o el motivo del fallo. */
    private String install(File apk) throws Exception {
        if (!getPackageManager().canRequestPackageInstalls()) {
            startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + getPackageName())));
            return "Permite instalar apps y vuelve a pulsar «Instalar»";
        }
        if (!sameSignature(apk)) {
            return "La versión nueva tiene otra firma: desinstala la app e instálala de nuevo";
        }
        Uri uri = FileProvider.getUriForFile(this, getPackageName() + ".fileprovider", apk);
        startActivity(new Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK));
        return "";
    }

    private boolean sameSignature(File apk) throws PackageManager.NameNotFoundException {
        if (Build.VERSION.SDK_INT < 28) return true;
        PackageManager pm = getPackageManager();
        PackageInfo next = pm.getPackageArchiveInfo(apk.getPath(), PackageManager.GET_SIGNING_CERTIFICATES);
        PackageInfo current = pm.getPackageInfo(getPackageName(), PackageManager.GET_SIGNING_CERTIFICATES);
        if (next == null || next.signingInfo == null || current.signingInfo == null) return true;
        Signature[] a = next.signingInfo.getApkContentsSigners();
        Signature[] b = current.signingInfo.getApkContentsSigners();
        return a == null || b == null || Arrays.equals(a, b);
    }
}
