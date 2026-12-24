package app.staffboard.mobile;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.DownloadManager;
import android.app.NotificationManager;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.net.http.SslCertificate;
import android.net.http.SslError;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.PowerManager;
import android.os.SystemClock;
import android.provider.MediaStore;
import android.provider.Settings;
import android.text.InputType;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.MimeTypeMap;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.SslErrorHandler;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebStorage;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;
import android.window.OnBackInvokedDispatcher;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.cert.CertificateException;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONObject;

/**
 * The boards on a phone or tablet: the server's own pages, over the whole screen. The first time it
 * asks which server; after that it opens where it was.
 */
public final class Main extends Activity {
    /** Whether the boards are being looked at: then the page shows what is new by itself. */
    static volatile boolean inFront;

    private static final int FILES = 1;
    private static final int MAY_NOTIFY = 2;

    private Kept kept;
    private Office office;
    private FrameLayout ground;
    private WebView web;
    /** Over the page: connecting, or that the server can't be reached. */
    private View panel;
    private boolean failed;
    /** What the trouble was, and what is typed in the form: to draw them again in other colours. */
    private int[] said;
    private EditText[] form;
    /** Something of the page is to be seen. */
    private boolean seen;
    private long goneAt = Long.MIN_VALUE / 2;
    private final Runnable slow = () -> {
        if (seen || failed || web == null || office == null) return;
        web.stopLoading();
        trouble(R.string.not_reached, R.string.not_reached_words);
    };
    private ValueCallback<Uri[]> choosing;
    private Uri photo;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        kept = new Kept(this);
        office = kept.office();
        ground = new FrameLayout(this);
        setContentView(ground);
        shade(kept.page().isEmpty() ? night() : kept.page().equals("dark"));
        ground.setOnApplyWindowInsetsListener((v, all) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                Insets i = all.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return WindowInsets.CONSUMED;
            }
            v.setPadding(all.getSystemWindowInsetLeft(), all.getSystemWindowInsetTop(), all.getSystemWindowInsetRight(), all.getSystemWindowInsetBottom());
            return all.consumeSystemWindowInsets();
        });
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::back);
        }
        // (Drawn again, or opened from the list of apps used lately: what was once pressed isn't pressed again.)
        boolean pressed = state == null && (getIntent().getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0;
        if (office == null) {
            connect("", "");
        } else {
            browser();
            String at = state == null ? null : state.getString("at");
            if (!pressed || !opens(getIntent())) load(at != null && office.has(at) ? at : office.origin() + "/");
        }
        if (pressed) typed(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (office != null && web != null) opens(intent);
        typed(intent);
    }

    @Override
    protected void onResume() {
        super.onResume();
        inFront = web != null && panel == null;
        if (web != null) web.onResume();
        PushService.see(this);
    }

    @Override
    protected void onPause() {
        inFront = false;
        if (web != null) CookieManager.getInstance().flush();
        super.onPause();
    }

    /** The device turned dark or light. The page follows by itself, and the rest here. */
    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        getTheme().applyStyle(R.style.App, true);
        shade(web == null || panel != null || kept.page().isEmpty() ? night() : kept.page().equals("dark"));
        if (panel == null) return;
        if (panel.getTag() != null) connect(form[0].getText().toString(), form[1].getText().toString());
        else if (failed) trouble(said[0], said[1]);
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        if (web != null && web.getUrl() != null) out.putString("at", web.getUrl());
    }

    @Override
    protected void onDestroy() {
        ground.removeCallbacks(slow);
        if (web != null) web.destroy();
        super.onDestroy();
    }

    /** A pressed notification: to its card. */
    private boolean opens(Intent i) {
        if (web == null) return false;
        String link = i.getStringExtra("link");
        long n = i.getLongExtra("n", 0);
        // (A page of this server only.)
        if (link == null || !link.matches("/[\\w/-]*")) return false;
        i.removeExtra("link");
        String to = office.origin() + link + (n > 0 ? "?n=" + n : "");
        if (web.getUrl() != null && office.has(web.getUrl()) && panel == null) {
            web.evaluateJavascript("(function(){if(window.SB&&SB.S&&SB.S.me){SB.read(" + n + ");SB.follow(" + JSONObject.quote(link) + ");return true}return false})()", done -> { if (!"true".equals(done)) load(to); });
        } else {
            load(to);
        }
        return true;
    }

    /** The QR code of a server: fills in the address, and the person presses Connect. */
    private void typed(Intent i) {
        Uri u = i.getData();
        if (u == null || !"staffboard".equals(u.getScheme()) || !"connect".equals(u.getHost())) return;
        i.setData(null);
        String address = u.getQueryParameter("address"), code = u.getQueryParameter("code");
        if (address != null) connect(address, code == null ? "" : code);
    }

    private void back() {
        if (panel != null && office != null && !failed) {
            unpanel();
        } else if (panel == null && web != null) {
            // What is open over the page closes first: a menu, a window, a card.
            web.evaluateJavascript("(function(){try{return !!(window.SB&&SB.back&&SB.back())}catch(e){return false}})()", closed -> {
                if ("true".equals(closed) || web == null) return;
                if (web.canGoBack()) web.goBack();
                else moveTaskToBack(true);
            });
        } else {
            moveTaskToBack(true);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        back();
    }

    // ----- the pages --------------------------------------------------------------------------------------------

    @SuppressLint({"SetJavaScriptEnabled", "AddJavascriptInterface"})
    private void browser() {
        if (web != null) {
            ground.removeView(web);
            web.destroy();
            web = null;
        }
        try {
            web = new WebView(this);
        } catch (RuntimeException e) {
            // (Android's own part for showing pages is missing, turned off, or being updated right now.)
            trouble(R.string.no_webview, R.string.no_webview_words);
            return;
        }
        web.setBackgroundColor(Color.TRANSPARENT);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        s.setGeolocationEnabled(false);
        s.setUserAgentString(s.getUserAgentString() + " StaffBoard/" + version());
        CookieManager.getInstance().setAcceptThirdPartyCookies(web, false);
        web.addJavascriptInterface(new Bridge(), "StaffBoardPhone");
        web.setWebViewClient(new Pages());
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> answer, FileChooserParams how) {
                return choose(answer, how);
            }
        });
        web.setDownloadListener((url, agent, disposition, kind, size) -> download(url));
        ground.addView(web, 0, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        web.requestFocus();
    }

    /** Every page the app itself opens goes through here: a new try. */
    private void load(String url) {
        if (web == null) return;
        failed = false;
        seen = false;
        web.loadUrl(url);
        // (An address nobody answers at keeps a page waiting for minutes.)
        ground.removeCallbacks(slow);
        ground.postDelayed(slow, 15_000);
    }

    private String version() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException e) {
            return "0";
        }
    }

    private final class Pages extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest q) {
            String to = q.getUrl().toString();
            if (office.has(to)) {
                if (String.valueOf(q.getUrl().getPath()).startsWith("/files/")) {
                    download(to);
                    return true;
                }
                return false;
            }
            // Other websites open in the browser, not in here.
            if (List.of("https", "http", "mailto", "tel").contains(String.valueOf(q.getUrl().getScheme()))) {
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, q.getUrl()).addCategory(Intent.CATEGORY_BROWSABLE));
                } catch (ActivityNotFoundException e) {
                    toast(R.string.nothing_opens);
                }
            }
            return true;
        }

        @Override
        public void onPageCommitVisible(WebView v, String url) {
            seen = true;
        }

        @Override
        public void onPageFinished(WebView v, String url) {
            seen = true;
            if (!failed && panel != null && panel.getTag() == null) unpanel();
        }

        @Override
        public void onReceivedError(WebView v, WebResourceRequest q, WebResourceError e) {
            if (q.isForMainFrame() && !failed) trouble(R.string.not_reached, R.string.not_reached_words);
        }

        /** Cloudflare answers by itself while the server is off. */
        @Override
        public void onReceivedHttpError(WebView v, WebResourceRequest q, WebResourceResponse r) {
            if (q.isForMainFrame() && r.getStatusCode() >= 500 && !failed) trouble(R.string.not_reached, R.string.server_off_words);
        }

        /** The office's own certificate isn't one Android knows: it is good when the office's authority signed it. */
        @Override
        public void onReceivedSslError(WebView v, SslErrorHandler answer, SslError e) {
            if (office.authority != null && office.has(e.getUrl()) && office.vouchesFor(shown(e.getCertificate()))) {
                answer.proceed();
            } else {
                answer.cancel();
                trouble(R.string.wrong_server, R.string.wrong_server_words);
            }
        }

        @Override
        public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) {
            // (Android needed the memory, or the page's engine stopped.)
            String at = v.getUrl();
            boolean again = SystemClock.elapsedRealtime() - goneAt < 10_000;
            goneAt = SystemClock.elapsedRealtime();
            ground.removeView(v);
            v.destroy();
            web = null;
            browser();
            if (web == null) return true;
            if (again) trouble(R.string.page_stopped, R.string.page_stopped_words);
            else load(at != null && office.has(at) ? at : office.origin() + "/");
            return true;
        }
    }

    private static X509Certificate shown(SslCertificate c) {
        if (Build.VERSION.SDK_INT >= 29) return c.getX509Certificate();
        byte[] der = SslCertificate.saveState(c).getByteArray("x509-certificate");
        try {
            return der == null ? null : (X509Certificate) CertificateFactory.getInstance("X.509").generateCertificate(new ByteArrayInputStream(der));
        } catch (CertificateException e) {
            return null;
        }
    }

    /** What the page may ask of the device. Only this server's pages are ever shown in here. */
    private final class Bridge {
        @JavascriptInterface
        public boolean on() {
            return !kept.key().isEmpty() && PushService.allowed(Main.this);
        }

        @JavascriptInterface
        public boolean wanted() {
            return kept.wanted() && PushService.allowed(Main.this);
        }

        @JavascriptInterface
        public String key() {
            return kept.key();
        }

        @JavascriptInterface
        public String name() {
            return (Build.MODEL.toLowerCase().startsWith(Build.MANUFACTURER.toLowerCase()) ? "" : Build.MANUFACTURER.substring(0, 1).toUpperCase() + Build.MANUFACTURER.substring(1) + " ") + Build.MODEL;
        }

        /** May this app show notifications? The answer goes to staffBoardAllowed(). */
        @JavascriptInterface
        public void ask() {
            runOnUiThread(() -> {
                if (PushService.allowed(Main.this)) {
                    allowed(true);
                } else if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED && !refusedBefore()) {
                    kept.asking("notifications");
                    requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, MAY_NOTIFY);
                } else {
                    // They were turned off by hand: only the settings can turn them on.
                    startActivity(new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, getPackageName()));
                    allowed(false);
                }
            });
        }

        /** The key the server gave this device: from now on it listens. */
        @JavascriptInterface
        public void keep(String key) {
            if (!key.matches("[0-9a-f]{64}")) return;
            kept.key(key);
            runOnUiThread(() -> {
                PushService.see(Main.this);
                if (!kept.asked("battery")) alwaysOn();
            });
        }

        /** Whether Android puts this app's connection to sleep to save battery. */
        @JavascriptInterface
        public boolean saving() {
            return !getSystemService(PowerManager.class).isIgnoringBatteryOptimizations(getPackageName());
        }

        @JavascriptInterface
        public void unsave() {
            runOnUiThread(Main.this::alwaysOn);
        }

        /** Someone signs out: nothing more is shown until someone signs in. */
        @JavascriptInterface
        public void forget() {
            kept.key("");
            runOnUiThread(() -> {
                PushService.see(Main.this);
                PushService.clear(Main.this);
            });
        }

        /** Notifications aren't wanted on this device. */
        @JavascriptInterface
        public void off() {
            kept.wanted(false);
            forget();
        }

        /** The page is dark, or light: what is around it follows. */
        @JavascriptInterface
        public void dark(boolean yes) {
            runOnUiThread(() -> {
                kept.page(yes ? "dark" : "light");
                shade(yes);
            });
        }

        @JavascriptInterface
        public String server() {
            return office.origin();
        }

        @JavascriptInterface
        public String version() {
            return Main.this.version();
        }

        /** Another server, or this one anew. */
        @JavascriptInterface
        public void connect() {
            runOnUiThread(() -> Main.this.connect("", ""));
        }
    }

    private boolean refusedBefore() {
        // (Android asks twice at most; after that it answers no by itself.)
        return kept.asked("notifications") && !shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS);
    }

    private void allowed(boolean yes) {
        if (web != null) web.evaluateJavascript("window.staffBoardAllowed&&staffBoardAllowed(" + yes + ")", null);
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] what, int[] answers) {
        super.onRequestPermissionsResult(code, what, answers);
        if (code == MAY_NOTIFY) allowed(answers.length > 0 && answers[0] == PackageManager.PERMISSION_GRANTED);
    }

    /** Android puts the network to sleep for most apps while the phone lies still: ask not to be one of them. */
    @SuppressLint("BatteryLife")
    private void alwaysOn() {
        if (getSystemService(PowerManager.class).isIgnoringBatteryOptimizations(getPackageName())) return;
        kept.asking("battery");
        try {
            startActivity(new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + getPackageName())));
        } catch (ActivityNotFoundException e) {
            // This device has no such setting.
        }
    }

    // ----- files -------------------------------------------------------------------------------------------------

    private boolean choose(ValueCallback<Uri[]> answer, WebChromeClient.FileChooserParams how) {
        if (choosing != null) choosing.onReceiveValue(null);
        choosing = answer;
        photo = null;
        Intent files = new Intent(Intent.ACTION_GET_CONTENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, how.getMode() == WebChromeClient.FileChooserParams.MODE_OPEN_MULTIPLE);
        Intent ask = Intent.createChooser(files, getString(R.string.add_a_file));
        if (Build.VERSION.SDK_INT >= 29 && getPackageManager().hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
            ContentValues v = new ContentValues();
            v.put(MediaStore.Images.Media.DISPLAY_NAME, "Photo " + new java.text.SimpleDateFormat("yyyy-MM-dd HHmmss", java.util.Locale.ROOT).format(new java.util.Date()) + ".jpg");
            v.put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg");
            photo = getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, v);
            if (photo != null) {
                Intent camera = new Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, photo).addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
                camera.setClipData(ClipData.newRawUri("", photo));
                ask.putExtra(Intent.EXTRA_INITIAL_INTENTS, new Intent[] {camera});
            }
        }
        try {
            startActivityForResult(ask, FILES);
        } catch (ActivityNotFoundException e) {
            chosen(null);
        }
        return true;
    }

    private void chosen(Uri[] all) {
        ValueCallback<Uri[]> to = choosing;
        choosing = null;
        if (to != null) to.onReceiveValue(all);
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        super.onActivityResult(code, result, data);
        if (code != FILES) return;
        List<Uri> all = new ArrayList<>();
        if (result == RESULT_OK) {
            ClipData many = data == null ? null : data.getClipData();
            if (many != null && many.getItemCount() > 0 && !(photo != null && photo.equals(many.getItemAt(0).getUri()))) {
                for (int i = 0; i < many.getItemCount(); i++) all.add(many.getItemAt(i).getUri());
            } else if (data != null && data.getData() != null) {
                all.add(data.getData());
            } else if (photo != null) {
                all.add(photo);
            }
        }
        // A photo that wasn't taken leaves nothing behind.
        if (photo != null && !all.contains(photo)) getContentResolver().delete(photo, null, null);
        photo = null;
        // (Only what another app handed over, never a file of this one.)
        all.removeIf(u -> !"content".equals(u.getScheme()) || String.valueOf(u.getAuthority()).startsWith(getPackageName()));
        chosen(all.isEmpty() ? null : all.toArray(new Uri[0]));
    }

    /** Bring a card's file into Downloads, and open it. */
    private void download(String url) {
        if (!office.has(url)) return;
        toast(R.string.downloading);
        String cookie = CookieManager.getInstance().getCookie(url);
        Office from = office;
        new Thread(() -> {
            Uri[] kept = {null};
            String[] kind = {null};
            try {
                HttpURLConnection c = from.open(url.substring(from.origin().length()));
                try {
                    if (cookie != null) c.setRequestProperty("Cookie", cookie);
                    c.setReadTimeout(60_000);
                    if (c.getResponseCode() != 200) throw new IOException("status " + c.getResponseCode());
                    String name = named(c.getHeaderField("Content-Disposition"), url);
                    kind[0] = kindOf(name, c.getContentType());
                    try (InputStream in = c.getInputStream()) {
                        kept[0] = keep(name, kind[0], in);
                    }
                } finally {
                    c.disconnect();
                }
            } catch (IOException e) {
                runOnUiThread(() -> toast(R.string.not_downloaded));
                return;
            }
            runOnUiThread(() -> {
                if ("application/vnd.android.package-archive".equals(kind[0])) {
                    // (A newer version of this app: Android installs it when the person opens it in Downloads.)
                    toast(R.string.update_there);
                    try {
                        startActivity(new Intent(DownloadManager.ACTION_VIEW_DOWNLOADS));
                    } catch (ActivityNotFoundException e) {
                        // The words say where it is.
                    }
                    return;
                }
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW).setDataAndType(kept[0], kind[0]).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION));
                } catch (ActivityNotFoundException e) {
                    toast(Build.VERSION.SDK_INT < 29 ? R.string.no_app_old : R.string.no_app);
                }
            });
        }).start();
    }

    /** The file's name as the server says it; filename* carries letters of every language. */
    static String named(String disposition, String url) {
        String name = null;
        if (disposition != null) {
            int at = disposition.indexOf("filename*=UTF-8''");
            if (at >= 0) name = Uri.decode(disposition.substring(at + 17).split(";")[0]);
        }
        if (name == null) name = URLUtil.guessFileName(url, disposition, null);
        name = name.replaceAll("[\\\\/:*?\"<>|\\p{Cntrl}]", "_").trim();
        return name.isEmpty() || name.startsWith(".") ? "file" + name : name;
    }

    private static String kindOf(String name, String said) {
        int dot = name.lastIndexOf('.');
        String k = dot < 0 ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase(java.util.Locale.ROOT));
        return k != null ? k : said == null ? "application/octet-stream" : said.split(";")[0].trim();
    }

    /** Where it can be opened from. On Android 8 and 9 it is in the app's own folder, and lent to the app that opens it. */
    private Uri keep(String name, String kind, InputStream in) throws IOException {
        if (Build.VERSION.SDK_INT < 29) {
            File dir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
            if (dir == null) throw new IOException("the storage isn't there");
            try (OutputStream out = new FileOutputStream(new File(dir, name))) {
                copy(in, out);
            }
            return Lent.of(this, name);
        }
        ContentValues v = new ContentValues();
        v.put(MediaStore.Downloads.DISPLAY_NAME, name);
        v.put(MediaStore.Downloads.MIME_TYPE, kind);
        v.put(MediaStore.Downloads.IS_PENDING, 1);
        Uri to = getContentResolver().insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
        if (to == null) throw new IOException("Downloads can't be written");
        try (OutputStream out = getContentResolver().openOutputStream(to)) {
            copy(in, out);
        } catch (IOException e) {
            getContentResolver().delete(to, null, null);
            throw e;
        }
        v.clear();
        v.put(MediaStore.Downloads.IS_PENDING, 0);
        getContentResolver().update(to, v, null, null);
        return to;
    }

    private static void copy(InputStream in, OutputStream out) throws IOException {
        byte[] some = new byte[65536];
        for (int n; (n = in.read(some)) > 0; ) out.write(some, 0, n);
    }

    private void toast(int words) {
        Toast.makeText(this, words, Toast.LENGTH_LONG).show();
    }

    // ----- connecting, and what is around the page ---------------------------------------------------------------

    private boolean night() {
        return (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @SuppressWarnings("deprecation")
    private void shade(boolean dark) {
        int colour = Color.parseColor(dark ? "#121110" : "#F6F5F2");
        ground.setBackgroundColor(colour);
        getWindow().setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(colour));
        if (Build.VERSION.SDK_INT >= 30) {
            int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            WindowInsetsController c = getWindow().getInsetsController();
            if (c != null) c.setSystemBarsAppearance(dark ? 0 : light, light);
        } else {
            int light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | (Build.VERSION.SDK_INT >= 27 ? View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR : 0);
            getWindow().getDecorView().setSystemUiVisibility(dark ? 0 : light);
        }
        if (Build.VERSION.SDK_INT < 35) {
            getWindow().setStatusBarColor(colour);
            getWindow().setNavigationBarColor(dark || Build.VERSION.SDK_INT >= 27 ? colour : Color.BLACK);
        }
    }

    private int dp(float n) {
        return Math.round(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, n, getResources().getDisplayMetrics()));
    }

    private void unpanel() {
        if (panel != null) ground.removeView(panel);
        panel = null;
        inFront = hasWindowFocus();
        if (web != null) web.requestFocus();
        shade(kept.page().isEmpty() ? night() : kept.page().equals("dark"));
    }

    /** A panel in the middle, wide enough for a phone and not too wide for a tablet. */
    private LinearLayout panel(boolean stays) {
        if (panel != null) ground.removeView(panel);
        ScrollView all = new ScrollView(this);
        all.setFillViewport(true);
        all.setBackgroundColor(getColor(R.color.ground));
        all.setTag(stays ? "stays" : null);
        LinearLayout middle = new LinearLayout(this);
        middle.setGravity(Gravity.CENTER);
        middle.setPadding(dp(22), dp(28), dp(22), dp(28));
        LinearLayout in = new LinearLayout(this) {
            @Override
            protected void onMeasure(int w, int h) {
                super.onMeasure(MeasureSpec.makeMeasureSpec(Math.min(MeasureSpec.getSize(w), dp(440)), MeasureSpec.getMode(w)), h);
            }
        };
        in.setOrientation(LinearLayout.VERTICAL);
        middle.addView(in, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        all.addView(middle);
        ImageView logo = new ImageView(this);
        logo.setImageResource(R.drawable.ic_front);
        GradientDrawable round = new GradientDrawable();
        round.setColor(getColor(R.color.rust_icon));
        round.setCornerRadius(dp(15));
        logo.setBackground(round);
        logo.setScaleType(ImageView.ScaleType.CENTER_CROP);
        LinearLayout.LayoutParams l = new LinearLayout.LayoutParams(dp(64), dp(64));
        l.bottomMargin = dp(20);
        in.addView(logo, l);
        ground.addView(all, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        panel = all;
        inFront = false;
        return in;
    }

    private TextView words(LinearLayout in, CharSequence text, float size, int colour, boolean bold, int below) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextSize(size);
        t.setTextColor(getColor(colour));
        if (bold) t.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        t.setLineSpacing(0, 1.15f);
        LinearLayout.LayoutParams l = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        l.bottomMargin = dp(below);
        in.addView(t, l);
        return t;
    }

    private EditText field(LinearLayout in, int label, int hint, String value, int type) {
        TextView l = words(in, getString(label), 14, R.color.ink, true, 5);
        EditText e = new EditText(this);
        e.setId(View.generateViewId());
        l.setLabelFor(e.getId());
        e.setHint(hint);
        e.setText(value);
        e.setSingleLine(true);
        e.setInputType(type);
        e.setTextSize(17);
        e.setTextColor(getColor(R.color.ink));
        e.setHintTextColor(getColor(R.color.faint));
        GradientDrawable box = new GradientDrawable();
        box.setColor(getColor(R.color.surface));
        box.setCornerRadius(dp(9));
        box.setStroke(dp(1), getColor(R.color.line));
        e.setBackground(box);
        e.setPadding(dp(13), dp(12), dp(13), dp(12));
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        p.bottomMargin = dp(16);
        in.addView(e, p);
        return e;
    }

    private Button button(LinearLayout in, int label, boolean first, Runnable act) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(16);
        b.setStateListAnimator(null);
        b.setTextColor(getColor(first ? R.color.on_rust : R.color.ink));
        GradientDrawable box = new GradientDrawable();
        box.setCornerRadius(dp(9));
        box.setColor(getColor(first ? R.color.rust : R.color.surface));
        if (!first) box.setStroke(dp(1), getColor(R.color.line));
        b.setBackground(box);
        b.setMinHeight(dp(50));
        b.setOnClickListener(v -> act.run());
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        p.topMargin = dp(first ? 4 : 10);
        in.addView(b, p);
        return b;
    }

    private void trouble(int title, int more) {
        failed = true;
        said = new int[] {title, more};
        // (Someone is typing another address: the page behind that form can wait.)
        if (panel != null && panel.getTag() != null) return;
        LinearLayout in = panel(false);
        words(in, getString(title), 23, R.color.ink, true, 8);
        words(in, getString(more), 16, R.color.faint, false, 8);
        words(in, office.origin(), 14, R.color.faint, false, 20);
        button(in, R.string.try_again, true, () -> {
            if (web == null) browser();
            if (web == null) return;
            String at = web.getUrl();
            load(at != null && office.has(at) ? at : office.origin() + "/");
        });
        button(in, R.string.other_address, false, () -> connect("", ""));
    }

    private void connect(String address, String code) {
        LinearLayout in = panel(true);
        words(in, getString(R.string.connect_title), 23, R.color.ink, true, 8);
        words(in, getString(R.string.connect_words), 16, R.color.faint, false, 22);
        EditText at = field(in, R.string.address, R.string.address_hint, !address.isEmpty() || office == null ? address : office.origin().substring(8), InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        EditText with = field(in, R.string.code, R.string.code_hint, code, InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        form = new EditText[] {at, with};
        at.setImeOptions(EditorInfo.IME_ACTION_NEXT);
        with.setImeOptions(EditorInfo.IME_ACTION_GO);
        TextView bad = words(in, "", 15, R.color.bad, false, 12);
        bad.setVisibility(View.GONE);
        bad.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        Button[] go = {null};
        View mine = panel;
        Runnable act = () -> {
            go[0].setEnabled(false);
            go[0].setText(R.string.connecting);
            bad.setVisibility(View.GONE);
            getSystemService(InputMethodManager.class).hideSoftInputFromWindow(at.getWindowToken(), 0);
            String a = at.getText().toString(), c = with.getText().toString();
            new Thread(() -> {
                Office found = null;
                String why = null;
                try {
                    found = Office.meet(a, c);
                } catch (IOException e) {
                    why = e.getMessage();
                }
                Office o = found;
                String words = why;
                runOnUiThread(() -> {
                    if (panel != mine || isDestroyed()) return;
                    if (o == null) {
                        bad.setText(words);
                        bad.setVisibility(View.VISIBLE);
                        go[0].setText(R.string.connect);
                        go[0].setEnabled(true);
                    } else {
                        use(o);
                    }
                });
            }).start();
        };
        go[0] = button(in, R.string.connect, true, act);
        with.setOnEditorActionListener((v, what, e) -> {
            if (go[0].isEnabled()) act.run();
            return true;
        });
        if (office != null) button(in, R.string.back_to_boards, false, () -> {
            unpanel();
            if (web == null || web.getUrl() == null || failed) {
                if (web == null) browser();
                load(office.origin() + "/");
            }
        });
    }

    private void use(Office o) {
        boolean another = office == null || !office.origin().equals(o.origin());
        Office before = office;
        String key = kept.key();
        try {
            kept.office(o);
        } catch (GeneralSecurityException e) {
            toast(R.string.wrong_server);
            return;
        }
        if (another && office != null) {
            // (Whoever was signed in at the other server isn't here, and that one stops telling this device.)
            leave(before, CookieManager.getInstance().getCookie(before.origin() + "/"), key);
            CookieManager.getInstance().removeAllCookies(null);
            WebStorage.getInstance().deleteAllData();
            getSystemService(NotificationManager.class).cancelAll();
        }
        office = o;
        PushService.see(this);
        unpanel();
        browser();
        load(o.origin() + "/");
    }

    /** Sign out at a server this device leaves. When it doesn't answer, it finds out by itself. */
    private static void leave(Office from, String cookie, String key) {
        if (cookie == null) return;
        new Thread(() -> {
            try {
                HttpURLConnection c = from.open("/api/logout");
                try {
                    c.setRequestMethod("POST");
                    c.setDoOutput(true);
                    c.setRequestProperty("Cookie", cookie);
                    c.setRequestProperty("Origin", from.origin());
                    c.setRequestProperty("Content-Type", "application/json");
                    try (OutputStream out = c.getOutputStream()) {
                        out.write((key.isEmpty() ? "{}" : "{\"device\":\"" + key + "\"}").getBytes(StandardCharsets.UTF_8));
                    }
                    c.getResponseCode();
                } finally {
                    c.disconnect();
                }
            } catch (IOException e) {
                // It isn't there any more.
            }
        }).start();
    }
}
