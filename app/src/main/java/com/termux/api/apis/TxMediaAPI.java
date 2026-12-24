package com.termux.api.apis;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.MediaSessionManager;
import android.media.session.PlaybackState;

import com.termux.api.TermuxApiReceiver;
import com.termux.api.util.ResultReturner;

import org.json.JSONObject;

/** Plano B (sem root) da ponte de mídia: ler e controlar o player do Android. */
public class TxMediaAPI {

    public static void onReceive(TermuxApiReceiver receiver, Context context, Intent intent) {
        final String action = String.valueOf(intent.getStringExtra("action"));
        ResultReturner.returnData(receiver, intent, out -> {
            try {
                out.println(run(context, action));
            } catch (Exception e) {
                out.println("error: " + e.getMessage());
            }
        });
    }

    private static String run(Context context, String action) throws Exception {
        // exige o acesso a notificações ligado para este app
        MediaSessionManager manager = context.getSystemService(MediaSessionManager.class);
        MediaController best = null;
        for (MediaController c : manager.getActiveSessions(new ComponentName(context, NotificationListAPI.NotificationService.class))) {
            if (c.getPackageName().equals(context.getPackageName())) continue;
            if (best == null) best = c;
            if (playing(c)) {
                best = c;
                break;
            }
        }
        if (action.equals("media")) {
            JSONObject json = new JSONObject();
            MediaMetadata m = best == null ? null : best.getMetadata();
            if (m == null) return json.toString();
            PlaybackState state = best.getPlaybackState();
            json.put("package", best.getPackageName());
            json.put("playing", playing(best));
            json.put("title", text(m, MediaMetadata.METADATA_KEY_TITLE));
            json.put("artist", text(m, MediaMetadata.METADATA_KEY_ARTIST));
            json.put("album", text(m, MediaMetadata.METADATA_KEY_ALBUM));
            json.put("duration_ms", Math.max(0, m.getLong(MediaMetadata.METADATA_KEY_DURATION)));
            json.put("position_ms", state == null ? 0 : Math.max(0, state.getPosition()));
            return json.toString();
        }
        if (best == null) throw new IllegalStateException("nenhum player ativo");
        MediaController.TransportControls t = best.getTransportControls();
        switch (action) {
            case "media-play": t.play(); break;
            case "media-pause": t.pause(); break;
            case "media-play-pause": if (playing(best)) t.pause(); else t.play(); break;
            case "media-next": t.skipToNext(); break;
            case "media-previous": t.skipToPrevious(); break;
            case "media-stop": t.stop(); break;
            default: throw new IllegalArgumentException("ação desconhecida: " + action);
        }
        return "ok";
    }

    private static boolean playing(MediaController c) {
        PlaybackState s = c.getPlaybackState();
        return s != null && s.getState() == PlaybackState.STATE_PLAYING;
    }

    private static String text(MediaMetadata m, String key) {
        CharSequence v = m.getText(key);
        return v == null ? "" : v.toString();
    }
}
