package com.ikerstudio.musicplayer;

import android.content.ComponentName;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import androidx.core.content.ContextCompat;
import androidx.media3.common.C;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MediaMetadata;
import androidx.media3.common.Player;
import androidx.media3.session.MediaController;
import androidx.media3.session.SessionCommand;
import androidx.media3.session.SessionToken;
import com.google.common.util.concurrent.ListenableFuture;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Mando del reproductor. Las órdenes llegan desde Rust y se encolan en el hilo principal
 * sin esperar respuesta (esperar bloquearía a NativeActivity); el estado se lee de una copia.
 */
final class Bridge {

    private final Handler main = new Handler(Looper.getMainLooper());
    private final List<Runnable> waiting = new ArrayList<>();
    private ListenableFuture<MediaController> future;
    private MediaController controller;

    private volatile String state = "{}";
    private volatile long position;
    private volatile long stamp;
    private volatile boolean advancing;

    private final Runnable poll = new Runnable() {
        @Override
        public void run() {
            snapshot(false);
            main.postDelayed(this, 500);
        }
    };

    Bridge(MainActivity activity) {
        SessionToken token = new SessionToken(activity, new ComponentName(activity, PlaybackService.class));
        future = new MediaController.Builder(activity, token).buildAsync();
        future.addListener(() -> {
            try {
                controller = future.get();
            } catch (Exception e) {
                return;
            }
            controller.addListener(new Player.Listener() {
                @Override
                public void onEvents(Player player, Player.Events events) {
                    snapshot(events.containsAny(Player.EVENT_TIMELINE_CHANGED, Player.EVENT_SHUFFLE_MODE_ENABLED_CHANGED));
                }
            });
            snapshot(true);
            for (Runnable r : waiting) r.run();
            waiting.clear();
            poll.run();
        }, ContextCompat.getMainExecutor(activity));
    }

    void release() {
        main.removeCallbacks(poll);
        MediaController.releaseFuture(future);
        controller = null;
    }

    private JSONArray queueIds = new JSONArray();
    private int queueIndex;

    /** Identificadores en el orden en que van a sonar (respetando el aleatorio). */
    private List<Integer> order() {
        List<Integer> out = new ArrayList<>();
        androidx.media3.common.Timeline timeline = controller.getCurrentTimeline();
        boolean shuffle = controller.getShuffleModeEnabled();
        int i = timeline.getFirstWindowIndex(shuffle);
        while (i != C.INDEX_UNSET && out.size() < timeline.getWindowCount()) {
            out.add(i);
            i = timeline.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, shuffle);
        }
        return out;
    }

    private void snapshot(boolean queueChanged) {
        if (controller == null) return;
        try {
            MediaItem item = controller.getCurrentMediaItem();
            if (queueChanged || queueIds.length() != controller.getMediaItemCount()) {
                queueIds = new JSONArray();
                for (int i : order()) queueIds.put(controller.getMediaItemAt(i).mediaId);
            }
            queueIndex = item == null ? 0 : Math.max(0, order().indexOf(controller.getCurrentMediaItemIndex()));
            long duration = controller.getDuration();
            position = controller.getCurrentPosition();
            stamp = SystemClock.elapsedRealtime();
            advancing = controller.isPlaying();
            state = new JSONObject()
                .put("id", item == null ? JSONObject.NULL : item.mediaId)
                .put("duration", duration == C.TIME_UNSET ? 0 : duration / 1000.0)
                .put("playing", controller.getPlayWhenReady() && controller.getPlaybackState() != Player.STATE_ENDED)
                .put("shuffle", controller.getShuffleModeEnabled())
                .put("repeat", controller.getRepeatMode())
                .put("queue", queueIds)
                .put("index", queueIndex)
                .toString();
        } catch (JSONException ignored) {
            // los valores son siempre válidos
        }
    }

    String state() {
        long now = position + (advancing ? SystemClock.elapsedRealtime() - stamp : 0);
        String base = state;
        if (base.length() <= 2) return base;
        return base.substring(0, base.length() - 1) + ",\"position\":" + now / 1000.0 + "}";
    }

    private void run(Runnable r) {
        main.post(() -> {
            if (controller == null) waiting.add(r);
            else {
                r.run();
                snapshot(false);
            }
        });
    }

    private static MediaItem item(JSONObject t) {
        Uri uri = Uri.parse(t.optString("id"));
        return new MediaItem.Builder()
            .setMediaId(t.optString("id"))
            .setRequestMetadata(new MediaItem.RequestMetadata.Builder().setMediaUri(uri).build())
            .setMediaMetadata(new MediaMetadata.Builder()
                .setTitle(t.optString("title"))
                .setArtist(t.optString("artist"))
                .setAlbumTitle(t.optString("album"))
                .build())
            .build();
    }

    private void custom(String action, Bundle args) {
        controller.sendCustomCommand(new SessionCommand(action, Bundle.EMPTY), args);
    }

    /** Órdenes de reproducción. */
    void command(String name, String arg) {
        run(() -> {
            try {
                switch (name) {
                    case "setQueue":
                    case "restore": {
                        // Al reabrir la app no se pisa lo que ya está sonando.
                        if (name.equals("restore") && controller.getMediaItemCount() > 0) return;
                        JSONObject o = new JSONObject(arg);
                        JSONArray list = o.getJSONArray("tracks");
                        List<MediaItem> items = new ArrayList<>(list.length());
                        for (int i = 0; i < list.length(); i++) items.add(item(list.getJSONObject(i)));
                        controller.setMediaItems(items, o.getInt("start"), (long) (o.getDouble("position") * 1000));
                        controller.prepare();
                        controller.setPlayWhenReady(o.getBoolean("play"));
                        break;
                    }
                    case "play": controller.prepare(); controller.play(); break;
                    case "pause": controller.pause(); break;
                    case "toggle":
                        if (controller.getPlayWhenReady() && controller.getPlaybackState() != Player.STATE_ENDED) controller.pause();
                        else {
                            if (controller.getPlaybackState() == Player.STATE_ENDED) controller.seekTo(0);
                            controller.prepare();
                            controller.play();
                        }
                        break;
                    case "next": controller.seekToNextMediaItem(); break;
                    case "prev": controller.seekToPrevious(); break;
                    case "seek": controller.seekTo((long) (Double.parseDouble(arg) * 1000)); break;
                    case "jump": {
                        List<Integer> order = order();
                        int i = Integer.parseInt(arg);
                        if (i >= 0 && i < order.size()) {
                            controller.seekTo(order.get(i), 0);
                            controller.play();
                        }
                        break;
                    }
                    case "remove": {
                        List<Integer> order = order();
                        int i = Integer.parseInt(arg);
                        if (i >= 0 && i < order.size()) controller.removeMediaItem(order.get(i));
                        break;
                    }
                    case "playNext":
                        controller.addMediaItem(Math.min(controller.getCurrentMediaItemIndex() + 1, controller.getMediaItemCount()), item(new JSONObject(arg)));
                        break;
                    case "enqueue": controller.addMediaItem(item(new JSONObject(arg))); break;
                    case "shuffle": controller.setShuffleModeEnabled(Boolean.parseBoolean(arg)); break;
                    case "repeat":
                        // Mismo orden que en Rust: no, todas, una.
                        controller.setRepeatMode(controller.getRepeatMode() == Player.REPEAT_MODE_OFF ? Player.REPEAT_MODE_ALL
                            : controller.getRepeatMode() == Player.REPEAT_MODE_ALL ? Player.REPEAT_MODE_ONE : Player.REPEAT_MODE_OFF);
                        break;
                    case "speed":
                        controller.setPlaybackSpeed(Math.max(0.5f, Math.min(2f, Float.parseFloat(arg))));
                        break;
                    case "eq": {
                        JSONArray g = new JSONArray(arg);
                        double[] gains = new double[g.length()];
                        for (int i = 0; i < gains.length; i++) gains[i] = g.getDouble(i);
                        Bundle b = new Bundle();
                        b.putDoubleArray("gains", gains);
                        custom(PlaybackService.EQ, b);
                        break;
                    }
                    case "skipsilence": {
                        Bundle b = new Bundle();
                        b.putBoolean("on", "1".equals(arg));
                        custom(PlaybackService.SKIP, b);
                        break;
                    }
                    case "sleep": {
                        Bundle b = new Bundle();
                        b.putLong("ms", Long.parseLong(arg) * 60000);
                        custom(PlaybackService.SLEEP, b);
                        break;
                    }
                    default: break;
                }
            } catch (JSONException | NumberFormatException ignored) {
                // orden mal formada
            }
        });
    }
}
