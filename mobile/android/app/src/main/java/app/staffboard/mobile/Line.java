package app.staffboard.mobile;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.nio.charset.StandardCharsets;
import java.util.List;

/**
 * The line to the server that notifications come through: one request whose answer never ends
 * (live.rs, /push/stream). The server says something at least every 45 seconds.
 */
final class Line {
    interface Hears {
        /** The line is open. */
        void open();

        /** Something came: "notice", "unread", "read" or "gone", with its JSON. */
        void event(String name, String data);

        /** Anything at all: it still works. */
        void beat();
    }

    /** The server doesn't know this device's key (any more). */
    static final class Refused extends IOException {}

    private final Office office;
    private final String key;
    private volatile HttpURLConnection now;
    private volatile boolean closed;

    Line(Office office, String key) {
        this.office = office;
        this.key = key;
    }

    /** Listens until the line ends. */
    void listen(Hears hears) throws IOException {
        HttpURLConnection c = now = office.open("/push/stream");
        try {
            c.setReadTimeout(100_000);
            c.setRequestProperty("Authorization", "Bearer " + key);
            c.setRequestProperty("Accept", "text/event-stream");
            c.setRequestProperty("Accept-Encoding", "identity");
            c.setUseCaches(false);
            if (closed) return;
            int status = c.getResponseCode();
            if (status == 401) throw new Refused();
            if (status != 200) throw new IOException("the server answered " + status);
            hears.open();
            BufferedReader in = new BufferedReader(new InputStreamReader(c.getInputStream(), StandardCharsets.UTF_8));
            String name = "";
            StringBuilder data = new StringBuilder();
            for (String l; !closed && (l = in.readLine()) != null; ) {
                hears.beat();
                if (l.isEmpty()) {
                    if (!name.isEmpty()) hears.event(name, data.toString());
                    name = "";
                    data.setLength(0);
                } else if (l.startsWith("event:")) {
                    name = l.substring(6).trim();
                } else if (l.startsWith("data:")) {
                    if (data.length() > 0) data.append('\n');
                    data.append(l.substring(l.startsWith("data: ") ? 6 : 5));
                }
            }
        } finally {
            c.disconnect();
        }
    }

    void close() {
        closed = true;
        HttpURLConnection c = now;
        // (Not on the main thread: closing may talk to the network.)
        if (c != null) new Thread(c::disconnect).start();
    }

    /** These were shown: the server needn't send them again. */
    void has(List<Long> ids) throws IOException {
        HttpURLConnection c = office.open("/push/ack");
        try {
            c.setRequestMethod("POST");
            c.setDoOutput(true);
            c.setRequestProperty("Authorization", "Bearer " + key);
            c.setRequestProperty("Content-Type", "application/json");
            try (OutputStream out = c.getOutputStream()) {
                out.write(("{\"ids\":" + ids + "}").getBytes(StandardCharsets.UTF_8));
            }
            if (c.getResponseCode() == 401) throw new Refused();
        } finally {
            c.disconnect();
        }
    }
}
