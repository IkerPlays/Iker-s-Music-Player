package com.ikerstudio.musicplayer;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.media.AudioManager;
import android.media.audiofx.Equalizer;
import android.os.Handler;
import android.os.Looper;
import androidx.annotation.NonNull;
import androidx.annotation.OptIn;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.MediaItem;
import androidx.media3.common.Player;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.session.MediaSession;
import androidx.media3.session.MediaSessionService;
import com.google.common.util.concurrent.Futures;
import com.google.common.util.concurrent.ListenableFuture;
import java.util.ArrayList;
import java.util.List;

/** Reproduce en segundo plano, con notificación, pantalla de bloqueo y botones de auriculares. */
@OptIn(markerClass = UnstableApi.class)
public class PlaybackService extends MediaSessionService {

    private static final double[] BANDS = { 60, 230, 910, 3600, 14000 };
    static PlaybackService instance;

    private ExoPlayer player;
    private MediaSession session;
    private Equalizer equalizer;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable sleep = () -> player.pause();

    @Override
    public void onCreate() {
        super.onCreate();
        AudioAttributes attributes = new AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
            .build();
        player = new ExoPlayer.Builder(this)
            .setAudioAttributes(attributes, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .build();
        AudioManager audio = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
        int sessionId = audio.generateAudioSessionId();
        player.setAudioSessionId(sessionId);
        try {
            equalizer = new Equalizer(0, sessionId);
        } catch (RuntimeException e) {
            equalizer = null; // algunos dispositivos no tienen ecualizador
        }
        player.addListener(new Player.Listener() {
            @Override
            public void onPlayWhenReadyChanged(boolean playWhenReady, int reason) {
                if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_END_OF_MEDIA_ITEM) player.setPauseAtEndOfMediaItems(false);
            }
        });

        PendingIntent open = PendingIntent.getActivity(
            this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        session = new MediaSession.Builder(this, player)
            .setSessionActivity(open)
            .setCallback(new MediaSession.Callback() {
                @NonNull
                @Override
                public ListenableFuture<List<MediaItem>> onAddMediaItems(
                    @NonNull MediaSession s, @NonNull MediaSession.ControllerInfo controller, @NonNull List<MediaItem> items) {
                    boolean own = getPackageName().equals(controller.getPackageName());
                    List<MediaItem> out = new ArrayList<>(items.size());
                    for (MediaItem item : items) {
                        if (own && item.requestMetadata.mediaUri != null) {
                            out.add(item.buildUpon().setUri(item.requestMetadata.mediaUri).build());
                        } else {
                            out.add(item);
                        }
                    }
                    return Futures.immediateFuture(out);
                }
            })
            .build();
        instance = this;
    }

    /** gains: dB en 60/230/910/3600/14000 Hz; se reparten entre las bandas del dispositivo. */
    void setEq(boolean enabled, double[] gains) {
        if (equalizer == null) return;
        try {
            short[] range = equalizer.getBandLevelRange();
            for (short b = 0; b < equalizer.getNumberOfBands(); b++) {
                double hz = equalizer.getCenterFreq(b) / 1000.0;
                double db = interpolate(hz, gains);
                short level = (short) Math.max(range[0], Math.min(range[1], db * 100));
                equalizer.setBandLevel(b, level);
            }
            equalizer.setEnabled(enabled);
        } catch (RuntimeException ignored) {
            // el efecto puede fallar en algunos modelos; la música sigue
        }
    }

    private static double interpolate(double hz, double[] gains) {
        if (hz <= BANDS[0]) return gains[0];
        for (int i = 1; i < BANDS.length; i++) {
            if (hz <= BANDS[i]) {
                double k = Math.log(hz / BANDS[i - 1]) / Math.log(BANDS[i] / BANDS[i - 1]);
                return gains[i - 1] + (gains[i] - gains[i - 1]) * k;
            }
        }
        return gains[gains.length - 1];
    }

    /** ms > 0: pausa dentro de ese tiempo; -1: al terminar la canción; 0: cancelar. */
    void setSleep(long ms) {
        handler.removeCallbacks(sleep);
        player.setPauseAtEndOfMediaItems(ms == -1);
        if (ms > 0) handler.postDelayed(sleep, ms);
    }

    @Override
    public MediaSession onGetSession(@NonNull MediaSession.ControllerInfo controllerInfo) {
        return session;
    }

    @Override
    public void onDestroy() {
        instance = null;
        handler.removeCallbacks(sleep);
        if (equalizer != null) equalizer.release();
        session.release();
        player.release();
        super.onDestroy();
    }
}
