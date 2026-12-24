package app.staffboard.mobile;

import android.content.Context;
import android.content.SharedPreferences;
import java.security.GeneralSecurityException;
import java.util.ArrayDeque;
import java.util.Arrays;

/** What this device remembers: its server, its key for notifications, and which ones it has shown. */
final class Kept {
    private final SharedPreferences p;

    Kept(Context c) {
        p = c.getApplicationContext().getSharedPreferences("staff-board", Context.MODE_PRIVATE);
    }

    Office office() {
        String t = p.getString("office", null);
        return t == null ? null : Office.of(t);
    }

    void office(Office o) throws GeneralSecurityException {
        Office had = office();
        SharedPreferences.Editor e = p.edit().putString("office", o.kept());
        // Another server doesn't know this device yet.
        if (had == null || !had.origin().equals(o.origin())) e.remove("key").remove("shown");
        e.apply();
    }

    String key() {
        return p.getString("key", "");
    }

    void key(String key) {
        if (key.isEmpty()) p.edit().remove("key").apply();
        else p.edit().putString("key", key).putBoolean("wanted", true).apply();
    }

    /** Whether notifications are wanted on this device, whoever is signed in. */
    boolean wanted() {
        return p.getBoolean("wanted", false);
    }

    void wanted(boolean yes) {
        p.edit().putBoolean("wanted", yes).apply();
    }

    /** Asked for something already? Android asks for notifications twice at most, and this app once for the battery. */
    boolean asked(String what) {
        return p.getBoolean("asked-" + what, false);
    }

    void asking(String what) {
        p.edit().putBoolean("asked-" + what, true).apply();
    }

    String page() {
        return p.getString("ground", "");
    }

    /** Whether the page is dark: known before it has loaded. */
    void page(String ground) {
        p.edit().putString("ground", ground).apply();
    }

    /** True the first time a notification's number is asked for. */
    synchronized boolean first(long id) {
        String n = Long.toString(id);
        ArrayDeque<String> shown = new ArrayDeque<>(Arrays.asList(p.getString("shown", "").split(",")));
        if (shown.contains(n)) return false;
        shown.addLast(n);
        while (shown.size() > 200) shown.removeFirst();
        p.edit().putString("shown", String.join(",", shown)).apply();
        return true;
    }
}
