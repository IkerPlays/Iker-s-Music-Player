package com.ikerstudio.musicplayer;

import android.content.ComponentName;
import android.net.Uri;
import android.os.Bundle;
import androidx.annotation.NonNull;
import androidx.core.content.ContextCompat;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MediaMetadata;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.session.MediaController;
import androidx.media3.session.SessionToken;
import com.getcapacitor.JSArray;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.google.common.util.concurrent.ListenableFuture;
import java.io.File;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Puente entre la interfaz y PlaybackService. */
@CapacitorPlugin(name = "MusicPlayer")
public class MusicPlayerPlugin extends Plugin {

    private interface Action {
        void run(MediaController player) throws Exception;
    }

    private ListenableFuture<MediaController> future;

    @Override
    public void load() {
        getActivity().runOnUiThread(this::connect);
    }

    private void connect() {
        SessionToken token = new SessionToken(getContext(), new ComponentName(getContext(), PlaybackService.class));
        future = new MediaController.Builder(getContext(), token).buildAsync();
        future.addListener(() -> {
            try {
                future.get().addListener(new Player.Listener() {
                    @Override
                    public void onEvents(@NonNull Player player, @NonNull Player.Events events) {
                        notifyListeners("state", state(player));
                    }

                    @Override
                    public void onPlayerError(@NonNull PlaybackException error) {
                        notifyListeners("error", new JSObject().put("message", "No se pudo reproducir la canción"));
                    }
                });
            } catch (Exception ignored) {
                // se reintenta en la siguiente llamada
            }
        }, ContextCompat.getMainExecutor(getContext()));
    }

    private void with(PluginCall call, Action action) {
        getActivity().runOnUiThread(() -> {
            if (future == null || future.isCancelled()) connect();
            future.addListener(() -> {
                try {
                    MediaController player = future.get();
                    if (!player.isConnected()) {
                        connect();
                        with(call, action);
                        return;
                    }
                    action.run(player);
                    if (!call.isReleased() && !"getQueue".equals(call.getMethodName())) call.resolve();
                } catch (Exception e) {
                    call.reject(e.getMessage());
                }
            }, ContextCompat.getMainExecutor(getContext()));
        });
    }

    private static JSObject state(Player p) {
        int s = p.getPlaybackState();
        JSObject o = new JSObject();
        o.put("index", p.getMediaItemCount() == 0 ? -1 : p.getCurrentMediaItemIndex());
        o.put("playing", p.getPlayWhenReady() && s != Player.STATE_ENDED && s != Player.STATE_IDLE);
        o.put("position", Math.max(0, p.getCurrentPosition()) / 1000.0);
        long duration = p.getDuration();
        o.put("duration", duration > 0 ? duration / 1000.0 : 0);
        return o;
    }

    private static List<MediaItem> items(PluginCall call) throws JSONException {
        JSONArray array = call.getArray("items", new JSArray());
        List<MediaItem> out = new ArrayList<>(array.length());
        for (int i = 0; i < array.length(); i++) {
            JSONObject t = array.getJSONObject(i);
            Uri uri = Uri.parse(t.getString("uri"));
            MediaMetadata.Builder meta = new MediaMetadata.Builder()
                .setTitle(t.optString("title"))
                .setArtist(t.optString("artist"))
                .setAlbumTitle(t.optString("album"));
            String art = t.optString("art");
            if (!art.isEmpty()) meta.setArtworkUri(Uri.fromFile(new File(art)));
            out.add(new MediaItem.Builder()
                .setMediaId(t.getString("id"))
                .setUri(uri)
                .setRequestMetadata(new MediaItem.RequestMetadata.Builder().setMediaUri(uri).setExtras(new Bundle()).build())
                .setMediaMetadata(meta.build())
                .build());
        }
        return out;
    }

    @PluginMethod
    public void setQueue(PluginCall call) {
        with(call, p -> {
            List<MediaItem> list = items(call);
            int index = Math.max(0, Math.min(call.getInt("index", 0), list.size() - 1));
            p.setMediaItems(list, index, (long) (call.getDouble("position", 0.0) * 1000));
            p.prepare();
            p.setPlayWhenReady(Boolean.TRUE.equals(call.getBoolean("autoplay", true)));
        });
    }

    /** Cambia la cola alrededor de la canción actual sin cortar el sonido. */
    @PluginMethod
    public void updateQueue(PluginCall call) {
        with(call, p -> {
            List<MediaItem> list = items(call);
            int index = call.getInt("index", 0);
            int count = p.getMediaItemCount();
            int current = p.getCurrentMediaItemIndex();
            if (count == 0 || index < 0 || index >= list.size() || !p.getMediaItemAt(current).mediaId.equals(list.get(index).mediaId)) {
                long position = p.getCurrentPosition();
                p.setMediaItems(list, Math.max(0, Math.min(index, list.size() - 1)), position);
                p.prepare();
                return;
            }
            if (current + 1 < count) p.removeMediaItems(current + 1, count);
            if (current > 0) p.removeMediaItems(0, current);
            if (index > 0) p.addMediaItems(0, list.subList(0, index));
            if (index + 1 < list.size()) p.addMediaItems(list.subList(index + 1, list.size()));
        });
    }

    @PluginMethod
    public void getQueue(PluginCall call) {
        with(call, p -> {
            JSArray ids = new JSArray();
            for (int i = 0; i < p.getMediaItemCount(); i++) ids.put(p.getMediaItemAt(i).mediaId);
            JSObject result = state(p);
            result.put("ids", ids);
            call.resolve(result);
        });
    }

    @PluginMethod
    public void play(PluginCall call) {
        with(call, p -> {
            if (p.getPlaybackState() == Player.STATE_IDLE) p.prepare();
            if (p.getPlaybackState() == Player.STATE_ENDED) p.seekTo(0);
            p.play();
        });
    }

    @PluginMethod
    public void pause(PluginCall call) {
        with(call, MediaController::pause);
    }

    @PluginMethod
    public void seek(PluginCall call) {
        with(call, p -> p.seekTo((long) (call.getDouble("position", 0.0) * 1000)));
    }

    @PluginMethod
    public void skipTo(PluginCall call) {
        with(call, p -> {
            int index = call.getInt("index", 0);
            if (index < 0 || index >= p.getMediaItemCount()) return;
            p.seekTo(index, 0);
            if (p.getPlaybackState() == Player.STATE_IDLE) p.prepare();
            p.play();
        });
    }

    @PluginMethod
    public void setRepeat(PluginCall call) {
        with(call, p -> {
            String mode = call.getString("mode", "off");
            p.setRepeatMode("one".equals(mode) ? Player.REPEAT_MODE_ONE : "all".equals(mode) ? Player.REPEAT_MODE_ALL : Player.REPEAT_MODE_OFF);
        });
    }

    @PluginMethod
    public void clear(PluginCall call) {
        with(call, p -> {
            p.stop();
            p.clearMediaItems();
        });
    }

    @PluginMethod
    public void setEq(PluginCall call) {
        with(call, p -> {
            JSONArray array = call.getArray("gains", new JSArray());
            double[] gains = new double[5];
            for (int i = 0; i < gains.length; i++) gains[i] = array.optDouble(i, 0);
            if (PlaybackService.instance != null) {
                PlaybackService.instance.setEq(Boolean.TRUE.equals(call.getBoolean("enabled", false)), gains);
            }
        });
    }

    @PluginMethod
    public void setSleep(PluginCall call) {
        with(call, p -> {
            if (PlaybackService.instance != null) PlaybackService.instance.setSleep(call.getData().optLong("ms", 0));
        });
    }

    @Override
    protected void handleOnDestroy() {
        if (future != null) MediaController.releaseFuture(future);
        future = null;
    }
}
