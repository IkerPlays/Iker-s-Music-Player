package com.ikerstudio.musicplayer;

import android.Manifest;
import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.ContentUris;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.UriPermission;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.MediaMetadataRetriever;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;
import android.provider.DocumentsContract;
import android.provider.MediaStore;
import android.util.Size;
import androidx.activity.result.ActivityResult;
import androidx.core.content.ContextCompat;
import com.getcapacitor.JSArray;
import com.getcapacitor.JSObject;
import com.getcapacitor.PermissionState;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.ActivityCallback;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.getcapacitor.annotation.Permission;
import com.getcapacitor.annotation.PermissionCallback;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Música del dispositivo (MediaStore) y carpetas/USB elegidas por el usuario (Storage Access Framework,
 * que funciona con memorias USB por OTG en móviles y tablets).
 */
@CapacitorPlugin(
    name = "MusicLibrary",
    permissions = {
        @Permission(alias = "audio", strings = { "android.permission.READ_MEDIA_AUDIO" }),
        @Permission(alias = "storage", strings = { Manifest.permission.READ_EXTERNAL_STORAGE })
    }
)
public class MusicLibraryPlugin extends Plugin {

    private static final String AUDIO_EXT = ".*\\.(mp3|m4a|m4b|aac|flac|wav|ogg|oga|opus)$";

    private final ExecutorService scans = Executors.newSingleThreadExecutor();
    private final ExecutorService files = Executors.newFixedThreadPool(2);
    private final Handler main = new Handler(Looper.getMainLooper());
    private BroadcastReceiver receiver;
    private String volumeSignature = "";

    // ---------- permisos ----------

    private String permissionAlias() {
        return Build.VERSION.SDK_INT >= 33 ? "audio" : "storage";
    }

    private boolean hasPermission() {
        return getPermissionState(permissionAlias()) == PermissionState.GRANTED;
    }

    @PluginMethod
    public void ensurePermissions(PluginCall call) {
        if (hasPermission()) call.resolve();
        else requestPermissionForAlias(permissionAlias(), call, "permissionDone");
    }

    @PermissionCallback
    private void permissionDone(PluginCall call) {
        call.resolve(new JSObject().put("source", hasPermission() ? deviceSource() : null));
    }

    // ---------- USB ----------

    @Override
    public void load() {
        volumeSignature = signature();
        receiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                boolean mounted = Intent.ACTION_MEDIA_MOUNTED.equals(intent.getAction());
                // MediaStore tarda un poco en indexar un USB recién montado.
                main.postDelayed(MusicLibraryPlugin.this::checkVolumes, mounted ? 2500 : 200);
            }
        };
        IntentFilter filter = new IntentFilter();
        filter.addAction(Intent.ACTION_MEDIA_MOUNTED);
        filter.addAction(Intent.ACTION_MEDIA_UNMOUNTED);
        filter.addAction(Intent.ACTION_MEDIA_EJECT);
        filter.addAction(Intent.ACTION_MEDIA_REMOVED);
        filter.addAction(Intent.ACTION_MEDIA_BAD_REMOVAL);
        filter.addDataScheme("file");
        ContextCompat.registerReceiver(getContext(), receiver, filter, ContextCompat.RECEIVER_EXPORTED);
    }

    @Override
    protected void handleOnResume() {
        main.postDelayed(this::checkVolumes, 500);
    }

    @Override
    protected void handleOnDestroy() {
        if (receiver != null) getContext().unregisterReceiver(receiver);
        scans.shutdownNow();
        files.shutdownNow();
    }

    private void checkVolumes() {
        String now = signature();
        if (now.equals(volumeSignature)) return;
        volumeSignature = now;
        notifyListeners("volumesChanged", new JSObject());
    }

    private String signature() {
        StringBuilder s = new StringBuilder(mediaVolumes().toString());
        for (StorageVolume v : mounted()) s.append('|').append(v.getUuid());
        return s.toString();
    }

    private List<StorageVolume> mounted() {
        StorageManager manager = (StorageManager) getContext().getSystemService(Context.STORAGE_SERVICE);
        List<StorageVolume> out = new ArrayList<>();
        for (StorageVolume v : manager.getStorageVolumes()) {
            String state = v.getState();
            if (v.isRemovable() && v.getUuid() != null && ("mounted".equals(state) || "mounted_ro".equals(state))) out.add(v);
        }
        return out;
    }

    private Set<String> mediaVolumes() {
        if (Build.VERSION.SDK_INT < 29) return new HashSet<>();
        return MediaStore.getExternalVolumeNames(getContext());
    }

    // ---------- fuentes ----------

    private static JSObject source(String id, String kind, String name, boolean available) {
        JSObject o = new JSObject();
        o.put("id", id);
        o.put("kind", kind);
        o.put("name", name);
        o.put("available", available);
        return o;
    }

    private JSObject deviceSource() {
        JSObject o = source("device", "device", "Este dispositivo", true);
        if (!hasPermission()) {
            o.put("needsAccess", true);
            o.put("volumeId", "device");
        }
        return o;
    }

    private static String volumeOf(Uri tree) {
        return DocumentsContract.getTreeDocumentId(tree).split(":", 2)[0];
    }

    private JSObject treeSource(Uri tree) {
        String[] parts = DocumentsContract.getTreeDocumentId(tree).split(":", 2);
        String folder = parts.length > 1 ? parts[1].substring(parts[1].lastIndexOf('/') + 1) : "";
        StorageVolume volume = null;
        for (StorageVolume v : mounted()) if (v.getUuid().equalsIgnoreCase(parts[0])) volume = v;
        boolean usbId = parts[0].matches("(?i)[0-9a-f]{4}-[0-9a-f]{4}|[0-9a-f]{16}");
        String name = folder;
        if (volume != null) name = volume.getDescription(getContext()) + (folder.isEmpty() ? "" : " · " + folder);
        if (name.isEmpty()) name = usbId ? "USB" : "Almacenamiento";
        JSObject o = source(tree.toString(), usbId ? "usb" : "folder", name, !usbId || volume != null);
        o.put("volumeId", parts[0]);
        return o;
    }

    private List<Uri> trees() {
        List<Uri> out = new ArrayList<>();
        for (UriPermission p : getContext().getContentResolver().getPersistedUriPermissions()) {
            if (p.isReadPermission() && DocumentsContract.isTreeUri(p.getUri())) out.add(p.getUri());
        }
        return out;
    }

    @PluginMethod
    public void getSources(PluginCall call) {
        JSArray list = new JSArray();
        list.put(deviceSource());
        Set<String> covered = new HashSet<>();
        for (Uri tree : trees()) {
            list.put(treeSource(tree));
            covered.add(volumeOf(tree).toLowerCase(Locale.ROOT));
        }
        Set<String> indexed = mediaVolumes();
        for (StorageVolume v : mounted()) {
            String uuid = v.getUuid().toLowerCase(Locale.ROOT);
            if (covered.contains(uuid)) continue;
            if (indexed.contains(uuid) && hasPermission()) {
                list.put(source("media:" + uuid, "usb", v.getDescription(getContext()), true));
            } else {
                JSObject o = source("vol:" + uuid, "usb", v.getDescription(getContext()), true);
                o.put("needsAccess", true);
                o.put("volumeId", v.getUuid());
                list.put(o);
            }
        }
        call.resolve(new JSObject().put("sources", list));
    }

    @PluginMethod
    public void pickFolder(PluginCall call) {
        String volumeId = call.getString("volumeId", "");
        if ("device".equals(volumeId)) {
            ensurePermissions(call);
            return;
        }
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        if (Build.VERSION.SDK_INT >= 29 && !volumeId.isEmpty()) {
            for (StorageVolume v : mounted()) {
                if (v.getUuid().equalsIgnoreCase(volumeId)) intent = v.createOpenDocumentTreeIntent();
            }
        }
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
        startActivityForResult(call, intent, "folderPicked");
    }

    @ActivityCallback
    private void folderPicked(PluginCall call, ActivityResult result) {
        if (call == null) return;
        Intent data = result.getData();
        if (result.getResultCode() != Activity.RESULT_OK || data == null || data.getData() == null) {
            call.resolve(new JSObject());
            return;
        }
        Uri tree = data.getData();
        getContext().getContentResolver().takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        call.resolve(new JSObject().put("source", treeSource(tree)));
    }

    @PluginMethod
    public void removeSource(PluginCall call) {
        String id = call.getString("id", "");
        for (Uri tree : trees()) {
            if (tree.toString().equals(id)) {
                getContext().getContentResolver().releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            }
        }
        call.resolve();
    }

    // ---------- escaneo ----------

    @PluginMethod
    public void scan(PluginCall call) {
        String id = call.getString("id", "");
        JSONArray known = call.getArray("known", new JSArray());
        scans.execute(() -> {
            try {
                JSArray tracks;
                if ("device".equals(id)) tracks = scanMediaStore(Build.VERSION.SDK_INT >= 29 ? "external_primary" : "external");
                else if (id.startsWith("media:")) tracks = scanMediaStore(id.substring(6));
                else tracks = scanTree(id, Uri.parse(id), known);
                call.resolve(new JSObject().put("tracks", tracks));
            } catch (Exception e) {
                call.reject("No se pudo leer: " + e.getMessage());
            }
        });
    }

    private static String text(Cursor c, String column) {
        int i = c.getColumnIndex(column);
        String s = i < 0 ? null : c.getString(i);
        return s == null ? "" : s;
    }

    private static long number(Cursor c, String column) {
        int i = c.getColumnIndex(column);
        return i < 0 ? 0 : c.getLong(i);
    }

    private JSArray scanMediaStore(String volume) throws JSONException {
        JSArray out = new JSArray();
        if (!hasPermission()) return out;
        Uri collection = MediaStore.Audio.Media.getContentUri(volume);
        try (Cursor c = getContext().getContentResolver().query(collection, null, MediaStore.Audio.Media.IS_MUSIC + " != 0", null, null)) {
            if (c == null) return out;
            while (c.moveToNext()) {
                String path = text(c, "_data");
                long duration = number(c, "duration");
                // Fuera notas de voz y sonidos muy cortos.
                if ((duration > 0 && duration < 10000) || path.contains("Voice Notes")) continue;
                Uri uri = ContentUris.withAppendedId(collection, number(c, "_id"));
                File file = new File(path);
                JSObject t = new JSObject();
                t.put("id", uri.toString());
                t.put("uri", uri.toString());
                t.put("title", text(c, "title"));
                t.put("artist", text(c, "artist"));
                t.put("album", text(c, "album"));
                t.put("albumArtist", text(c, "album_artist"));
                t.put("duration", duration / 1000.0);
                t.put("trackNo", number(c, "track") % 1000);
                t.put("year", number(c, "year"));
                t.put("folder", file.getParent() == null ? "" : file.getParent());
                t.put("mtime", number(c, "date_modified") * 1000);
                t.put("size", number(c, "_size"));
                out.put(t);
            }
        }
        return out;
    }

    private static final class Doc {
        String id;
        String name;
        String parent;
        String folder;
        long mtime;
        long size;
    }

    private static String baseName(String name) {
        int dot = name.lastIndexOf('.');
        return (dot < 0 ? name : name.substring(0, dot)).toLowerCase(Locale.ROOT);
    }

    private JSArray scanTree(String sourceId, Uri tree, JSONArray known) throws JSONException {
        Map<String, JSONObject> cache = new HashMap<>();
        for (int i = 0; i < known.length(); i++) cache.put(known.getJSONObject(i).getString("id"), known.getJSONObject(i));

        List<Doc> audio = new ArrayList<>();
        Map<String, String> lyrics = new HashMap<>();
        ArrayDeque<String[]> queue = new ArrayDeque<>();
        String[] rootParts = DocumentsContract.getTreeDocumentId(tree).split(":", 2);
        queue.add(new String[] { DocumentsContract.getTreeDocumentId(tree), rootParts.length > 1 ? rootParts[1] : "USB" });
        String[] columns = {
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
            DocumentsContract.Document.COLUMN_SIZE
        };
        while (!queue.isEmpty() && audio.size() < 30000) {
            String[] dir = queue.poll();
            Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, dir[0]);
            try (Cursor c = getContext().getContentResolver().query(children, columns, null, null, null)) {
                if (c == null) continue;
                while (c.moveToNext()) {
                    String id = c.getString(0);
                    String name = c.getString(1);
                    if (name == null || name.startsWith(".")) continue;
                    if (DocumentsContract.Document.MIME_TYPE_DIR.equals(c.getString(2))) {
                        if (!name.equalsIgnoreCase("Android")) queue.add(new String[] { id, dir[1].isEmpty() ? name : dir[1] + "/" + name });
                        continue;
                    }
                    String lower = name.toLowerCase(Locale.ROOT);
                    if (lower.endsWith(".lrc")) {
                        lyrics.put(dir[0] + "/" + baseName(name), DocumentsContract.buildDocumentUriUsingTree(tree, id).toString());
                    } else if (lower.matches(AUDIO_EXT)) {
                        Doc d = new Doc();
                        d.id = id;
                        d.name = name;
                        d.parent = dir[0];
                        d.folder = dir[1];
                        d.mtime = c.getLong(3);
                        d.size = c.getLong(4);
                        audio.add(d);
                    }
                }
            } catch (SecurityException | IllegalArgumentException e) {
                if (audio.isEmpty() && queue.isEmpty()) throw e;
            }
        }

        JSArray out = new JSArray();
        for (int i = 0; i < audio.size(); i++) {
            Doc d = audio.get(i);
            String uri = DocumentsContract.buildDocumentUriUsingTree(tree, d.id).toString();
            JSObject t = new JSObject();
            t.put("id", uri);
            t.put("uri", uri);
            t.put("folder", d.folder);
            t.put("mtime", d.mtime);
            t.put("size", d.size);
            String lrc = lyrics.get(d.parent + "/" + baseName(d.name));
            if (lrc != null) t.put("lrcUri", lrc);
            JSONObject old = cache.get(uri);
            if (old != null && old.optLong("mtime") == d.mtime && old.optLong("size") == d.size) {
                for (String key : new String[] { "title", "artist", "album", "albumArtist", "duration", "trackNo" }) t.put(key, old.opt(key));
            } else {
                readTags(Uri.parse(uri), d.name, t);
            }
            out.put(t);
            if (i % 10 == 9 || i == audio.size() - 1) {
                notifyListeners("scanProgress", new JSObject().put("sourceId", sourceId).put("done", i + 1).put("total", audio.size()));
            }
        }
        return out;
    }

    private void readTags(Uri uri, String name, JSObject t) {
        int dot = name.lastIndexOf('.');
        t.put("title", dot < 0 ? name : name.substring(0, dot));
        MediaMetadataRetriever r = new MediaMetadataRetriever();
        try {
            r.setDataSource(getContext(), uri);
            putIf(t, "title", r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE));
            putIf(t, "artist", r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST));
            putIf(t, "album", r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM));
            putIf(t, "albumArtist", r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUMARTIST));
            String duration = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION);
            if (duration != null) t.put("duration", Long.parseLong(duration) / 1000.0);
            String track = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_CD_TRACK_NUMBER);
            if (track != null) t.put("trackNo", Integer.parseInt(track.split("/")[0].trim()));
        } catch (Exception ignored) {
            // sin etiquetas: se muestra el nombre del archivo
        } finally {
            release(r);
        }
    }

    private static void putIf(JSObject o, String key, String value) {
        if (value != null && !value.trim().isEmpty()) o.put(key, value);
    }

    private static void release(MediaMetadataRetriever r) {
        try {
            r.release();
        } catch (Exception ignored) {
            // nada que hacer
        }
    }

    // ---------- carátulas y letras ----------

    @PluginMethod
    public void getArtwork(PluginCall call) {
        Uri uri = Uri.parse(call.getString("uri", ""));
        files.execute(() -> {
            String path = "";
            try {
                path = artwork(uri);
            } catch (Exception ignored) {
                // sin carátula
            }
            call.resolve(new JSObject().put("path", path));
        });
    }

    private String artwork(Uri uri) throws Exception {
        byte[] data = null;
        MediaMetadataRetriever r = new MediaMetadataRetriever();
        try {
            r.setDataSource(getContext(), uri);
            data = r.getEmbeddedPicture();
        } finally {
            release(r);
        }
        Bitmap bitmap = null;
        if (data != null) {
            BitmapFactory.Options options = new BitmapFactory.Options();
            options.inJustDecodeBounds = true;
            BitmapFactory.decodeByteArray(data, 0, data.length, options);
            options.inSampleSize = Math.max(1, Math.max(options.outWidth, options.outHeight) / 700);
            options.inJustDecodeBounds = false;
            bitmap = BitmapFactory.decodeByteArray(data, 0, data.length, options);
        } else if (Build.VERSION.SDK_INT >= 29 && MediaStore.AUTHORITY.equals(uri.getAuthority())) {
            bitmap = getContext().getContentResolver().loadThumbnail(uri, new Size(600, 600), null);
        }
        if (bitmap == null) return "";
        ByteArrayOutputStream jpeg = new ByteArrayOutputStream();
        bitmap.compress(Bitmap.CompressFormat.JPEG, 88, jpeg);
        byte[] bytes = jpeg.toByteArray();
        StringBuilder name = new StringBuilder();
        for (byte b : MessageDigest.getInstance("SHA-1").digest(bytes)) name.append(String.format("%02x", b));
        File dir = new File(getContext().getCacheDir(), "art");
        if (!dir.isDirectory() && !dir.mkdirs()) return "";
        File file = new File(dir, name + ".jpg");
        if (!file.exists()) {
            try (FileOutputStream stream = new FileOutputStream(file)) {
                stream.write(bytes);
            }
        }
        return file.getAbsolutePath();
    }

    @PluginMethod
    public void readLyrics(PluginCall call) {
        String uri = call.getString("uri", "");
        String lrc = call.getString("lrcUri", "");
        files.execute(() -> {
            String text = null;
            try {
                if (!lrc.isEmpty()) {
                    try (InputStream in = getContext().getContentResolver().openInputStream(Uri.parse(lrc))) {
                        text = decode(in);
                    }
                }
                if (text == null || text.trim().isEmpty()) {
                    try (InputStream in = getContext().getContentResolver().openInputStream(Uri.parse(uri))) {
                        text = TagLyrics.read(in);
                    }
                }
            } catch (Exception ignored) {
                // sin letra local
            }
            call.resolve(new JSObject().put("text", text == null ? "" : text));
        });
    }

    /** UTF-8 y, si no lo es, Windows-1252 (muchos .lrc antiguos). */
    private static String decode(InputStream in) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] buffer = new byte[8192];
        int n;
        while ((n = in.read(buffer)) > 0 && out.size() < 1_000_000) out.write(buffer, 0, n);
        byte[] bytes = out.toByteArray();
        String text;
        try {
            text = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
        } catch (CharacterCodingException e) {
            text = new String(bytes, java.nio.charset.Charset.forName("windows-1252"));
        }
        return text.startsWith("\uFEFF") ? text.substring(1) : text;
    }
}
