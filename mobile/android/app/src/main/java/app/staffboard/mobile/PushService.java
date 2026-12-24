package app.staffboard.mobile;

import android.app.AlarmManager;
import android.app.ForegroundServiceStartNotAllowedException;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.ConnectivityManager;
import android.net.Network;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.Log;
import java.io.IOException;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Listens to the team's own server and shows what comes. No push service of another company is in
 * between, so Android wants a (silent) notification of its own while it listens.
 */
public final class PushService extends Service {
    private static final String TAG = "StaffBoard";
    private static final String NEWS = "news";
    private static final String LINE = "line";
    private static final int OWN = 1;
    /** Apart from the news: that there is nothing to be heard until someone does something. */
    private static final String SIGN_IN = "sign in", STOPPED = "stopped";
    /** Android lets the network sleep; now and then this looks whether the line still works. */
    private static final long LOOK = 15 * 60_000;

    private final Object bell = new Object();
    private Kept kept;
    private NotificationManager notes;
    private PowerManager.WakeLock awake;
    private ConnectivityManager.NetworkCallback networks;
    private volatile Line line;
    private volatile long heard;
    private volatile boolean open;
    private volatile boolean ending;
    private boolean ring;
    private Thread worker;

    /** Start listening, or stop, as this device's settings say. */
    static void see(Context c) {
        Kept k = new Kept(c);
        Intent i = new Intent(c, PushService.class);
        if (k.office() == null || k.key().isEmpty()) {
            c.stopService(i);
            return;
        }
        try {
            c.startForegroundService(i);
        } catch (IllegalStateException e) {
            // (In the background, some phones don't allow it. It starts when the app is opened.)
            if (Build.VERSION.SDK_INT < 31 || !(e instanceof ForegroundServiceStartNotAllowedException)) throw e;
            stopped(c);
        }
    }

    static boolean allowed(Context c) {
        return c.getSystemService(NotificationManager.class).areNotificationsEnabled();
    }

    private static void channels(Context c) {
        NotificationChannel news = new NotificationChannel(NEWS, c.getString(R.string.channel_news), NotificationManager.IMPORTANCE_HIGH);
        news.enableVibration(true);
        NotificationChannel own = new NotificationChannel(LINE, c.getString(R.string.channel_line), NotificationManager.IMPORTANCE_MIN);
        own.setDescription(c.getString(R.string.channel_line_words));
        own.setShowBadge(false);
        c.getSystemService(NotificationManager.class).createNotificationChannels(List.of(news, own));
    }

    /** Android doesn't let it listen from the background now: opening the app is enough to go on. */
    private static void stopped(Context c) {
        Log.w(TAG, "listening starts when the app is opened");
        channels(c);
        say(c, STOPPED, 3, R.string.stopped, R.string.stopped_words);
    }

    private static void say(Context c, String tag, int id, int title, int words) {
        PendingIntent open = PendingIntent.getActivity(c, id, new Intent(c, Main.class), PendingIntent.FLAG_IMMUTABLE);
        c.getSystemService(NotificationManager.class).notify(tag, id, new Notification.Builder(c, NEWS).setSmallIcon(R.drawable.ic_notice).setColor(c.getColor(R.color.rust_icon)).setContentTitle(c.getString(title)).setContentText(c.getString(words)).setStyle(new Notification.BigTextStyle().bigText(c.getString(words))).setContentIntent(open).setOnlyAlertOnce(true).setAutoCancel(true).build());
    }

    /** What was read elsewhere goes here too: only these are still unread. */
    private void only(JSONArray unread) {
        Set<Integer> still = new HashSet<>();
        for (int i = 0; i < unread.length(); i++) still.add((int) unread.optLong(i));
        for (var s : notes.getActiveNotifications()) if (NEWS.equals(s.getTag()) && !still.contains(s.getId())) notes.cancel(s.getTag(), s.getId());
    }

    static void clear(Context c) {
        NotificationManager n = c.getSystemService(NotificationManager.class);
        for (var s : n.getActiveNotifications()) if (NEWS.equals(s.getTag())) n.cancel(s.getTag(), s.getId());
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        kept = new Kept(this);
        notes = getSystemService(NotificationManager.class);
        channels(this);
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "staff-board:line");
        awake.setReferenceCounted(false);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        try {
            if (Build.VERSION.SDK_INT >= 34) startForeground(OWN, own(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
            else startForeground(OWN, own());
        } catch (IllegalStateException e) {
            // (Android stopped it, started it again by itself, and doesn't let it listen now. It tries again later.)
            if (kept.office() != null && !kept.key().isEmpty()) {
                stopped(this);
                lookLater();
            }
            stopSelf();
            return START_NOT_STICKY;
        }
        if (kept.office() == null || kept.key().isEmpty()) {
            stopSelf();
            return START_NOT_STICKY;
        }
        notes.cancel(STOPPED, 3);
        notes.cancel(SIGN_IN, 2);
        awake.acquire(20_000);
        lookLater();
        if (worker == null) {
            watchNetworks();
            worker = new Thread(this::work, "staff-board line");
            worker.start();
        } else if (heard != 0 && SystemClock.elapsedRealtime() - heard > 100_000 || !kept.key().equals(listening)) {
            // It hasn't said anything for too long, or someone else signed in: a new line.
            again();
        }
        return START_STICKY;
    }

    private void lookLater() {
        PendingIntent p = PendingIntent.getForegroundService(this, 0, new Intent(this, PushService.class), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        getSystemService(AlarmManager.class).setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + LOOK, p);
    }

    private void watchNetworks() {
        if (networks != null) return;
        networks = new ConnectivityManager.NetworkCallback() {
            private Network had = getSystemService(ConnectivityManager.class).getActiveNetwork();

            @Override
            public void onAvailable(Network n) {
                // From Wi-Fi to the mobile network, or back in the office: the old line is dead.
                if (!n.equals(had)) again();
                had = n;
            }
        };
        getSystemService(ConnectivityManager.class).registerDefaultNetworkCallback(networks);
    }

    /** Close the line and connect at once, without waiting. */
    private void again() {
        Line l = line;
        if (l != null) l.close();
        synchronized (bell) {
            ring = true;
            bell.notifyAll();
        }
    }

    private volatile String listening = "";

    private void work() {
        int tries = 0;
        while (!ending) {
            Office office = kept.office();
            String key = kept.key();
            if (office == null || key.isEmpty()) break;
            listening = key;
            Line l = line = new Line(office, key);
            boolean[] opened = {false};
            try {
                l.listen(new Line.Hears() {
                    @Override
                    public void open() {
                        opened[0] = open = true;
                        beat();
                        notes.notify(OWN, own());
                    }

                    @Override
                    public void event(String name, String data) {
                        awake.acquire(10_000);
                        came(l, name, data);
                    }

                    @Override
                    public void beat() {
                        heard = SystemClock.elapsedRealtime();
                    }
                });
            } catch (Line.Refused e) {
                if (kept.key().equals(key)) gone();
            } catch (IOException e) {
                Log.i(TAG, "the line ended: " + e.getMessage());
            }
            open = false;
            if (ending) break;
            tries = opened[0] ? 0 : Math.min(tries + 1, 8);
            if (tries == 1 && !kept.key().isEmpty()) notes.notify(OWN, own());
            synchronized (bell) {
                try {
                    // 2 seconds, then longer each time, 5 minutes at most.
                    if (!ring) bell.wait(Math.min(2000L << tries, 300_000));
                } catch (InterruptedException e) {
                    break;
                }
                ring = false;
            }
        }
        // (On the main thread, like starting: someone may have signed in again meanwhile.)
        new Handler(Looper.getMainLooper()).post(() -> {
            worker = null;
            if (ending) return;
            if (kept.office() == null || kept.key().isEmpty()) {
                stopSelf();
            } else {
                worker = new Thread(this::work, "staff-board line");
                worker.start();
            }
        });
    }

    private void came(Line l, String name, String data) {
        switch (name) {
            case "notice" -> {
                try {
                    JSONObject m = new JSONObject(data);
                    long id = m.getLong("id");
                    // (In front, the page shows it by itself.)
                    if (kept.first(id) && (!Main.inFront || "test".equals(m.optString("kind")))) show(id, m);
                    l.has(List.of(id));
                } catch (JSONException | IOException e) {
                    // It comes again on the next line, and isn't shown twice.
                    Log.i(TAG, "a notification: " + e.getMessage());
                }
            }
            case "read" -> clear(this);
            case "unread" -> {
                try {
                    only(new JSONObject(data).getJSONArray("ids"));
                } catch (JSONException e) {
                    Log.i(TAG, "what is unread: " + e.getMessage());
                }
            }
            case "gone" -> gone();
            default -> { }
        }
    }

    private void show(long id, JSONObject m) {
        Intent i = new Intent(this, Main.class).setAction("open " + id).putExtra("link", m.optString("link", "/news")).putExtra("n", id);
        PendingIntent open = PendingIntent.getActivity(this, 0, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        String body = m.optString("body");
        notes.notify(NEWS, (int) id, new Notification.Builder(this, NEWS)
            .setSmallIcon(R.drawable.ic_notice)
            .setColor(getColor(R.color.rust_icon))
            .setContentTitle(m.optString("title", getString(R.string.app_name)))
            .setContentText(body.split("\n")[0])
            .setStyle(new Notification.BigTextStyle().bigText(body))
            .setCategory("due".equals(m.optString("kind")) ? Notification.CATEGORY_REMINDER : Notification.CATEGORY_MESSAGE)
            // On a locked phone only that there is something, if its owner wants that.
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(new Notification.Builder(this, NEWS).setSmallIcon(R.drawable.ic_notice).setColor(getColor(R.color.rust_icon)).setContentTitle(getString(R.string.app_name)).build())
            .setNumber(m.optInt("unread"))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build());
    }

    /** The server doesn't know this device any more: signed out elsewhere, or removed. */
    private void gone() {
        kept.key("");
        if (kept.wanted() && !Main.inFront) say(this, SIGN_IN, 2, R.string.signed_out, R.string.signed_out_words);
    }

    private Notification own() {
        PendingIntent p = PendingIntent.getActivity(this, 4, new Intent(this, Main.class), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, LINE)
            .setSmallIcon(R.drawable.ic_notice)
            .setContentTitle(getString(open || heard == 0 ? R.string.listening : R.string.waiting_line))
            .setContentIntent(p)
            .setOngoing(true)
            .setShowWhen(false)
            .build();
    }

    @Override
    public void onDestroy() {
        ending = true;
        again();
        if (networks != null) getSystemService(ConnectivityManager.class).unregisterNetworkCallback(networks);
        if (awake.isHeld()) awake.release();
        if (kept.key().isEmpty()) {
            getSystemService(AlarmManager.class).cancel(PendingIntent.getForegroundService(this, 0, new Intent(this, PushService.class), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
        }
        super.onDestroy();
    }
}
