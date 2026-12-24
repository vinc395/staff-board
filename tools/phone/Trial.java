package app.staffboard.mobile;

import java.io.IOException;
import java.util.List;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/** The Android app's own way of connecting and listening, on a computer (tools/try-phone.js). */
final class Trial {
    static int bad = 0;

    interface Act {
        void run() throws Exception;
    }

    static void check(String words, Act act) {
        try {
            act.run();
            System.out.println("  ok   " + words);
        } catch (Exception | AssertionError e) {
            bad++;
            System.out.println("  BAD  " + words + "\n       " + e);
        }
    }

    static void same(Object got, Object want) {
        if (!String.valueOf(got).equals(String.valueOf(want))) throw new AssertionError("is " + got + ", not " + want);
    }

    static String refused(String address, String code) throws Exception {
        try {
            Office.meet(address, code);
        } catch (Office.Trouble e) {
            return e.getMessage();
        }
        throw new AssertionError(address + " was let through");
    }

    public static void main(String[] a) throws Exception {
        String at = a[0], code = a[1], other = a[2], key = a[3];
        LinkedBlockingQueue<String> came = new LinkedBlockingQueue<>();
        Office[] o = {null};
        check("addresses, however they are typed", () -> {
            same(String.join(" ", List.of(Office.typed(" https://Board.Example.com/b/1 ", 443)).stream().map(String::valueOf).toList()), "board.example.com 443");
            same(String.join(" ", List.of(Office.typed("192.168.1.20:9000", 8773)).stream().map(String::valueOf).toList()), "192.168.1.20 9000");
            same(String.join(" ", List.of(Office.typed("[fd00::1]:9000", 8773)).stream().map(String::valueOf).toList()), "fd00::1 9000");
            for (String no : new String[] {"a b", "http://", "x:99999", "a@b.example.com", "-x"}) try { Office.typed(no, 1); throw new AssertionError(no); } catch (Office.Trouble e) { /* as it should */ }
        });
        check("in the office: found by its code, and kept", () -> {
            o[0] = Office.meet(at, code.toLowerCase());
            same(o[0].origin(), "https://" + at);
            Office again = Office.of(o[0].kept());
            same(again.origin() + again.vouchesFor(null) + again.authority.equals(o[0].authority), o[0].origin() + "falsetrue");
        });
        check("a wrong code, no code, and another server with the right one are refused", () -> {
            same(refused(at, "ABCD-EFGH-2345").startsWith("The code doesn't belong"), true);
            same(refused(at, "ABC").startsWith("The connection code has twelve"), true);
            same(refused(at, "").contains("Type its connection code too"), true);
            same(refused(other, code).startsWith("The code doesn't belong"), true);
            same(refused("127.0.0.1:9", code).startsWith("Nothing answers"), true);
        });
        check("after that only the office's server is trusted", () -> {
            String[] p = other.split(":");
            try {
                new Office(p[0], Integer.parseInt(p[1]), o[0].authority).open("/hello").getResponseCode();
            } catch (IOException e) {
                same(e.toString().contains("not the office's server"), true);
                return;
            }
            throw new AssertionError("the other server was trusted");
        });
        check("only its own pages belong to it", () -> {
            same("" + o[0].has("https://" + at + "/b/1") + o[0].has("http://" + at + "/") + o[0].has("https://x@" + at + "/") + o[0].has("https://" + other + "/") + o[0].has("https://example.com/https://" + at), "truefalsefalsefalsefalse");
        });
        check("a wrong key is refused", () -> {
            try {
                new Line(o[0], "0".repeat(64)).listen(null);
            } catch (Line.Refused e) {
                return;
            }
            throw new AssertionError("it wasn't");
        });
        Line line = new Line(o[0], key);
        Thread t = new Thread(() -> {
            try {
                line.listen(new Line.Hears() {
                    public void open() { came.add("open"); }
                    public void event(String name, String data) { came.add(name + " " + data); }
                    public void beat() { }
                });
                came.add("ended");
            } catch (IOException e) {
                came.add("ended");
            }
        });
        t.start();
        check("the line opens, and a notification comes and is said to have come", () -> {
            same(came.poll(8, TimeUnit.SECONDS), "open");
            same(came.poll(8, TimeUnit.SECONDS).startsWith("hello "), true);
            System.out.println("LISTENING");
            String n = came.poll(15, TimeUnit.SECONDS);
            // (First the numbers of all that is unread, so what was read elsewhere goes from the screen.)
            same(n != null && n.matches("unread \\{\"ids\":\\[\\d+(,\\d+)*\\]\\}"), true);
            n = came.poll(15, TimeUnit.SECONDS);
            same(n != null && n.startsWith("notice ") && n.contains("Größe prüfen"), true);
            line.has(List.of(Long.parseLong(n.replaceFirst("(?s).*\"id\":(\\d+).*", "$1"))));
            System.out.println("HAS");
        });
        // (Android ends a closed line at once. This computer's Java waits for the next thing said on it.)
        check("once closed, nothing more is heard", () -> {
            came.clear();
            line.close();
            Thread.sleep(300);
            System.out.println("CLOSED");
            same(came.poll(15, TimeUnit.SECONDS), "ended");
        });
        System.exit(bad);
    }
}
