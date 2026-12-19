package com.ikerstudio.musicplayer;

import android.Manifest;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.content.UriPermission;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.media.MediaScannerConnection;
import android.os.Build;
import android.os.Environment;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;
import android.provider.DocumentsContract;
import android.provider.MediaStore;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Música del dispositivo (MediaStore, incluidos los USB que indexa) y carpetas o memorias
 * elegidas por el usuario (Storage Access Framework). Se llama desde un hilo de Rust.
 */
final class Library {

    private static final String AUDIO_EXT = ".*\\.(mp3|m4a|m4b|aac|flac|wav|ogg|oga|opus|mp4)$";

    private final Context context;
    private final Map<String, String> sidecars = new HashMap<>();

    Library(Context context) {
        this.context = context;
    }

    static String permission() {
        return Build.VERSION.SDK_INT >= 33 ? Manifest.permission.READ_MEDIA_AUDIO : Manifest.permission.READ_EXTERNAL_STORAGE;
    }

    private Set<String> mediaVolumes() {
        Set<String> out = new HashSet<>();
        if (Build.VERSION.SDK_INT >= 29) out.addAll(MediaStore.getExternalVolumeNames(context));
        else out.add("external");
        return out;
    }

    /** Cambia al conectar o quitar una memoria. */
    String volumes() {
        StringBuilder s = new StringBuilder();
        StorageManager manager = (StorageManager) context.getSystemService(Context.STORAGE_SERVICE);
        for (StorageVolume v : manager.getStorageVolumes()) {
            if (v.isRemovable() && "mounted".equals(v.getState().replace("_ro", ""))) s.append(v.getUuid()).append('|');
        }
        return s.append(mediaVolumes()).toString();
    }

    String scan() {
        JSONArray out = new JSONArray();
        Set<String> seen = new HashSet<>();
        synchronized (sidecars) {
            sidecars.clear();
        }
        if (context.checkSelfPermission(permission()) == PackageManager.PERMISSION_GRANTED) {
            for (String volume : mediaVolumes()) {
                try {
                    mediaStore(volume, out, seen);
                } catch (Exception ignored) {
                    // una memoria a medio montar no estropea el resto
                }
            }
        }
        for (UriPermission p : context.getContentResolver().getPersistedUriPermissions()) {
            if (!p.isReadPermission() || !DocumentsContract.isTreeUri(p.getUri())) continue;
            try {
                tree(p.getUri(), out);
            } catch (Exception ignored) {
                // la memoria no está conectada
            }
        }
        return out.toString();
    }

    String sidecar(String id) {
        synchronized (sidecars) {
            return sidecars.getOrDefault(id, "");
        }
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

    private void mediaStore(String volume, JSONArray out, Set<String> seen) throws JSONException {
        Uri collection = MediaStore.Audio.Media.getContentUri(volume);
        boolean usb = !"external_primary".equals(volume) && !"external".equals(volume);
        try (Cursor c = context.getContentResolver().query(collection, null, MediaStore.Audio.Media.IS_MUSIC + " != 0", null, null)) {
            if (c == null) return;
            while (c.moveToNext()) {
                String path = text(c, "_data");
                long duration = number(c, "duration");
                // Fuera notas de voz y sonidos muy cortos.
                if ((duration > 0 && duration < 10000) || path.contains("Voice Notes")) continue;
                String id = ContentUris.withAppendedId(collection, number(c, "_id")).toString();
                if (!seen.add(path.isEmpty() ? id : path)) continue;
                String artist = text(c, "artist");
                out.put(new JSONObject()
                    .put("id", id)
                    .put("title", text(c, "title"))
                    .put("artist", MediaStore.UNKNOWN_STRING.equals(artist) ? "" : artist)
                    .put("album", text(c, "album"))
                    .put("filename", path.isEmpty() ? text(c, "_display_name") : new File(path).getName())
                    .put("duration", duration / 1000.0)
                    .put("track_no", number(c, "track") % 1000)
                    .put("source", usb ? "usb:" + volume : "local")
                    .put("modified", number(c, "date_modified")));
            }
        }
    }

    private static String baseName(String name) {
        int dot = name.lastIndexOf('.');
        return (dot < 0 ? name : name.substring(0, dot)).toLowerCase(Locale.ROOT);
    }

    /** Las etiquetas de estos archivos las lee Rust; aquí solo se listan. */
    private void tree(Uri tree, JSONArray out) throws JSONException {
        String root = DocumentsContract.getTreeDocumentId(tree);
        boolean usb = root.split(":", 2)[0].matches("(?i)[0-9a-f]{4}-[0-9a-f]{4}|[0-9a-f]{16}");
        ArrayDeque<String> queue = new ArrayDeque<>();
        queue.add(root);
        String[] columns = {
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED
        };
        while (!queue.isEmpty() && out.length() < 30000) {
            String dir = queue.poll();
            Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, dir);
            Map<String, String> lyrics = new HashMap<>();
            Map<String, String> audio = new HashMap<>();
            try (Cursor c = context.getContentResolver().query(children, columns, null, null, null)) {
                if (c == null) continue;
                while (c.moveToNext()) {
                    String id = c.getString(0);
                    String name = c.getString(1);
                    if (name == null || name.startsWith(".")) continue;
                    if (DocumentsContract.Document.MIME_TYPE_DIR.equals(c.getString(2))) {
                        if (!name.equalsIgnoreCase("Android")) queue.add(id);
                        continue;
                    }
                    String uri = DocumentsContract.buildDocumentUriUsingTree(tree, id).toString();
                    String lower = name.toLowerCase(Locale.ROOT);
                    if (lower.endsWith(".lrc")) {
                        lyrics.put(baseName(name), uri);
                    } else if (lower.matches(AUDIO_EXT)) {
                        audio.put(uri, name);
                        out.put(new JSONObject()
                            .put("id", uri)
                            .put("title", name.substring(0, name.lastIndexOf('.')))
                            .put("artist", "")
                            .put("album", "")
                            .put("filename", name)
                            .put("duration", 0)
                            .put("source", usb ? "usb:" + root : "local")
                            .put("modified", c.getLong(3) / 1000));
                    }
                }
            }
            synchronized (sidecars) {
                for (Map.Entry<String, String> a : audio.entrySet()) {
                    String lrc = lyrics.get(baseName(a.getValue()));
                    if (lrc != null) sidecars.put(a.getKey(), lrc);
                }
            }
        }
    }

    private static final String SAVE_DIR = "Iker's Music Player";

    private static String mimeFor(String name) {
        String n = name.toLowerCase(Locale.ROOT);
        if (n.endsWith(".m4a") || n.endsWith(".mp4")) return "audio/mp4";
        if (n.endsWith(".flac")) return "audio/flac";
        if (n.endsWith(".ogg") || n.endsWith(".opus")) return "audio/ogg";
        if (n.endsWith(".wav")) return "audio/wav";
        if (n.endsWith(".aac")) return "audio/aac";
        return "audio/mpeg";
    }

    private static void copy(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] buf = new byte[64 * 1024];
        for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
        out.flush();
    }

    /** Guarda una canción bajada en la música del teléfono (Música/Iker's Music Player). arg = ruta + "\n" + nombre. */
    String saveAudio(String arg) {
        try {
            int nl = arg.indexOf('\n');
            if (nl < 0) return "error: argumento no válido";
            File src = new File(arg.substring(0, nl));
            String name = new File(arg.substring(nl + 1)).getName();
            if (name.isEmpty() || !src.isFile()) return "error: no existe el archivo";
            if (Build.VERSION.SDK_INT >= 29) {
                String relative = Environment.DIRECTORY_MUSIC + "/" + SAVE_DIR + "/";
                Uri base = MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
                try (Cursor c = context.getContentResolver().query(base, new String[] {MediaStore.Audio.Media._ID},
                    MediaStore.Audio.Media.DISPLAY_NAME + "=? AND " + MediaStore.Audio.Media.RELATIVE_PATH + "=?",
                    new String[] {name, relative}, null)) {
                    if (c != null && c.moveToFirst()) return "ok"; // ya estaba guardada
                }
                ContentValues v = new ContentValues();
                v.put(MediaStore.Audio.Media.DISPLAY_NAME, name);
                v.put(MediaStore.Audio.Media.MIME_TYPE, mimeFor(name));
                v.put(MediaStore.Audio.Media.RELATIVE_PATH, relative);
                v.put(MediaStore.Audio.Media.IS_PENDING, 1);
                Uri uri = context.getContentResolver().insert(base, v);
                if (uri == null) return "error: Android no dejó crear el archivo";
                try (InputStream in = new FileInputStream(src); OutputStream out = context.getContentResolver().openOutputStream(uri)) {
                    if (out == null) return "error: no se pudo escribir";
                    copy(in, out);
                } catch (Exception e) {
                    context.getContentResolver().delete(uri, null, null);
                    throw e;
                }
                v.clear();
                v.put(MediaStore.Audio.Media.IS_PENDING, 0);
                context.getContentResolver().update(uri, v, null, null);
            } else {
                File dir = new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), SAVE_DIR);
                if (!dir.isDirectory() && !dir.mkdirs()) return "error: no se pudo crear la carpeta de música";
                File dest = new File(dir, name);
                if (!dest.exists()) {
                    try (InputStream in = new FileInputStream(src); OutputStream out = new java.io.FileOutputStream(dest)) {
                        copy(in, out);
                    }
                }
                MediaScannerConnection.scanFile(context, new String[] {dest.getPath()}, null, null);
            }
            return "ok";
        } catch (Exception e) {
            return "error: " + e.getMessage();
        }
    }
}
