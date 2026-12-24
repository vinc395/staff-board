package app.staffboard.mobile;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.cert.CertificateException;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;
import java.util.Locale;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509TrustManager;

/**
 * The team's server, and how this device knows it is really that one.
 *
 * <p>Over the internet (a Cloudflare Tunnel) it has a certificate every device knows. In the office it
 * has one of its own: its connection code, typed once, says which certificate that is, and from then
 * on only that one is trusted. The same way the program does it on other computers (tls.rs).
 *
 * <p>Nothing of Android is in here, so the trials run it on a computer too.
 */
final class Office {
    /** What the server's office door is, when only a name was typed. */
    static final int USUAL_PORT = 8773;

    private static final String PLAIN = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    private static final int WAIT = 12_000;

    /** Something to tell the person who connects. */
    static final class Trouble extends IOException {
        Trouble(String words) {
            super(words);
        }
    }

    final String host;
    final int port;
    /** The office's own certificate authority; none for an address on the internet. */
    final X509Certificate authority;
    private SSLSocketFactory sockets;

    Office(String host, int port, X509Certificate authority) {
        this.host = host;
        this.port = port;
        this.authority = authority;
    }

    String origin() {
        return "https://" + (host.contains(":") ? "[" + host + "]" : host) + (port == 443 ? "" : ":" + port);
    }

    /** Whether a web address is one of this server's. */
    boolean has(String url) {
        try {
            URL u = new URL(url);
            return u.getProtocol().equals("https") && u.getHost().replace("[", "").replace("]", "").equalsIgnoreCase(host) && (u.getPort() < 0 ? 443 : u.getPort()) == port && u.getUserInfo() == null;
        } catch (IOException e) {
            return false;
        }
    }

    // ----- kept on the device

    String kept() throws GeneralSecurityException {
        return host + "\n" + port + "\n" + (authority == null ? "" : Base64.getEncoder().encodeToString(authority.getEncoded()));
    }

    static Office of(String kept) {
        try {
            String[] p = kept.split("\n", -1);
            return new Office(p[0], Integer.parseInt(p[1]), p[2].isEmpty() ? null : certificate(Base64.getDecoder().decode(p[2])));
        } catch (RuntimeException | GeneralSecurityException e) {
            return null;
        }
    }

    private static X509Certificate certificate(byte[] der) throws CertificateException {
        return (X509Certificate) CertificateFactory.getInstance("X.509").generateCertificate(new ByteArrayInputStream(der));
    }

    // ----- meeting it

    /** Name and port of a typed address; whatever is around them (https://, a path) is left out. */
    static Object[] typed(String address, int usual) throws Trouble {
        String a = address.trim().toLowerCase(Locale.ROOT).replaceFirst("^[a-z]+://", "").replaceFirst("[/?#].*$", "");
        int port = usual;
        String host = a;
        int colon = a.lastIndexOf(':');
        if (a.startsWith("[")) {
            int end = a.indexOf(']');
            host = end > 0 ? a.substring(1, end) : "";
            colon = end > 0 && a.startsWith(":", end + 1) ? end + 1 : -1;
        } else if (colon >= 0) {
            host = a.substring(0, colon);
        }
        if (colon >= 0) {
            try {
                port = Integer.parseInt(a.substring(colon + 1));
            } catch (NumberFormatException e) {
                port = 0;
            }
        }
        boolean fits = a.startsWith("[") ? host.matches("[0-9a-f:.]+") : host.matches("[a-z0-9]([a-z0-9.-]*[a-z0-9])?");
        if (!fits || port < 1 || port > 65535) {
            throw new Trouble("Type the address as you were given it, for example board.example.com or 192.168.1.20.");
        }
        return new Object[] {host, port};
    }

    static String typedCode(String code) {
        String c = code.toUpperCase(Locale.ROOT).replaceAll("[^A-Z0-9]", "");
        return c.matches("[" + PLAIN + "]{12}") ? c : null;
    }

    private static boolean inside(String host) {
        return !host.contains(".") || host.endsWith(".local") || host.matches("10\\..*|192\\.168\\..*|172\\.(1[6-9]|2\\d|3[01])\\..*|169\\.254\\..*|127\\..*");
    }

    /** Find the server at a typed address and make sure it is one. Talks to it: not on the main thread. */
    static Office meet(String address, String code) throws IOException {
        if (address.trim().isEmpty()) {
            throw new Trouble("Type the address first.");
        }
        boolean office = !code.trim().isEmpty();
        Object[] at = typed(address, office ? USUAL_PORT : 443);
        String host = (String) at[0];
        int port = (int) at[1];
        if (!office && inside(host)) {
            throw new Trouble("This is an address in the office. Type its connection code too: it is beside the address, under Settings, Other computers.");
        }
        X509Certificate authority = null;
        if (office) {
            String wanted = typedCode(code);
            if (wanted == null) {
                throw new Trouble("The connection code has twelve letters and digits, like ABCD-EFGH-2345.");
            }
            authority = byCode(host, port, wanted);
        }
        Office o = new Office(host, port, authority);
        HttpURLConnection c = null;
        try {
            c = o.open("/hello");
            if (c.getResponseCode() != 200 || !read(c.getInputStream(), 4096).contains("staff-board-main-copy")) {
                throw new Trouble("Something answers at this address, but it isn't Staff Board" + (office ? "." : ", or access from outside is turned off there."));
            }
        } catch (Trouble e) {
            throw e;
        } catch (IOException e) {
            throw new Trouble("Nothing answers at " + o.origin() + ". Is the address right, and is this device " + (office ? "in the office's Wi-Fi?" : "on the internet?"));
        } finally {
            if (c != null) c.disconnect();
        }
        return o;
    }

    /** Take a look at the certificates a server shows, send nothing, and find the one with this code. */
    private static X509Certificate byCode(String host, int port, String wanted) throws IOException {
        List<X509Certificate> seen = new ArrayList<>();
        HttpsURLConnection c = (HttpsURLConnection) new URL(new Office(host, port, null).origin() + "/hello").openConnection();
        c.setConnectTimeout(WAIT);
        c.setReadTimeout(WAIT);
        c.setSSLSocketFactory(factory(new Trusting() {
            @Override
            void look(X509Certificate[] chain) throws CertificateException {
                seen.addAll(List.of(chain));
                throw new CertificateException("only looking");
            }
        }));
        try {
            c.getResponseCode();
        } catch (IOException e) {
            if (seen.isEmpty()) {
                throw new Trouble("Nothing answers at " + host + ", port " + port + ". Is this device in the office's Wi-Fi, and is the server on?");
            }
        } finally {
            c.disconnect();
        }
        for (X509Certificate x : seen) {
            try {
                if (code(x.getEncoded()).equals(wanted)) return x;
            } catch (GeneralSecurityException e) {
                // Not this one.
            }
        }
        throw new Trouble("The code doesn't belong to the server at this address. Check both, and ask whoever looks after Staff Board when they are right: then something else is answering there.");
    }

    /** The connection code of a certificate, without its dashes: PBKDF2, as tls.rs works it out. */
    static String code(byte[] der) throws GeneralSecurityException {
        Mac mac = Mac.getInstance("HmacSHA256");
        mac.init(new SecretKeySpec(der, "HmacSHA256"));
        mac.update("staff-board connection code".getBytes(StandardCharsets.US_ASCII));
        byte[] u = mac.doFinal(new byte[] {0, 0, 0, 1});
        byte[] sum = u.clone();
        for (int i = 1; i < 100_000; i++) {
            u = mac.doFinal(u);
            for (int k = 0; k < sum.length; k++) sum[k] ^= u[k];
        }
        long bits = 0;
        for (int i = 0; i < 8; i++) bits = bits << 8 | (sum[i] & 0xff);
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < 12; i++) out.append(PLAIN.charAt((int) (bits >>> (59 - 5 * i) & 31)));
        return out.toString();
    }

    // ----- asking it

    /** The office's own certificate is good when the authority signed it and it is in date. */
    boolean vouchesFor(X509Certificate shown) {
        if (authority == null || shown == null) return false;
        try {
            shown.verify(authority.getPublicKey());
            shown.checkValidity();
            return shown.getIssuerX500Principal().equals(authority.getSubjectX500Principal());
        } catch (GeneralSecurityException e) {
            return false;
        }
    }

    HttpURLConnection open(String path) throws IOException {
        HttpsURLConnection c = (HttpsURLConnection) new URL(origin() + path).openConnection();
        c.setInstanceFollowRedirects(false);
        c.setConnectTimeout(WAIT);
        c.setReadTimeout(WAIT);
        if (authority != null) {
            if (sockets == null) {
                sockets = factory(new Trusting() {
                    @Override
                    void look(X509Certificate[] chain) throws CertificateException {
                        if (chain.length == 0 || !vouchesFor(chain[0])) throw new CertificateException("not the office's server");
                    }
                });
            }
            c.setSSLSocketFactory(sockets);
            // (It is known by its authority, which signs for nobody else: whichever of its addresses was typed.)
            c.setHostnameVerifier((name, session) -> name.equalsIgnoreCase(host));
        }
        return c;
    }

    static String read(InputStream from, int most) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] some = new byte[2048];
        for (int n; out.size() < most && (n = from.read(some)) > 0; ) out.write(some, 0, n);
        return out.toString("UTF-8");
    }

    private abstract static class Trusting implements X509TrustManager {
        abstract void look(X509Certificate[] chain) throws CertificateException;

        @Override
        public void checkServerTrusted(X509Certificate[] chain, String type) throws CertificateException {
            look(chain);
        }

        @Override
        public void checkClientTrusted(X509Certificate[] chain, String type) throws CertificateException {
            throw new CertificateException("not a server");
        }

        @Override
        public X509Certificate[] getAcceptedIssuers() {
            return new X509Certificate[0];
        }
    }

    private static SSLSocketFactory factory(TrustManager trust) throws IOException {
        try {
            SSLContext c = SSLContext.getInstance("TLS");
            c.init(null, new TrustManager[] {trust}, null);
            return c.getSocketFactory();
        } catch (GeneralSecurityException e) {
            throw new IOException(e);
        }
    }
}
