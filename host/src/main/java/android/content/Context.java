package android.content;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.HexFormat;
import java.util.Locale;
import java.util.concurrent.ConcurrentHashMap;

/** Android's Context on desktop: a data folder, with SharedPreferences stored as files in it. */
public class Context {
    public static final int MODE_PRIVATE = 0;

    private static final class PrefsStore {
        final File dir;
        final ConcurrentHashMap<String, SharedPreferences> prefs = new ConcurrentHashMap<>();
        PrefsStore(File dir) { this.dir = dir; }
    }

    private static volatile PrefsStore store = new PrefsStore(new File(System.getProperty("user.home"), ".yomi-host"));

    public Context() {}

    public static void setDataDir(File dir) {
        store = new PrefsStore(dir);
    }

    public File getFilesDir() { return mk(new File(store.dir, "files")); }
    public File getCacheDir() { return mk(new File(store.dir, "cache")); }
    public String getPackageName() { return "app.yomi"; }
    public Context getApplicationContext() { return this; }

    public SharedPreferences getSharedPreferences(String name, int mode) {
        PrefsStore snap = store;
        return snap.prefs.computeIfAbsent(name, n -> new FilePreferences(new File(mk(new File(snap.dir, "prefs")), safe(n) + ".properties")));
    }

    public void startActivity(Intent intent) {}

    public android.content.res.Resources getResources() { return android.content.res.Resources.getSystem(); }

    public android.os.Looper getMainLooper() { return android.os.Looper.getMainLooper(); }

    public static final String DISPLAY_SERVICE = "display";

    public Object getSystemService(String name) {
        if (ACTIVITY_SERVICE.equals(name)) return new android.app.ActivityManager();
        return DISPLAY_SERVICE.equals(name) ? new android.hardware.display.DisplayManager() : null;
    }

    public File getCodeCacheDir() { return mk(new File(store.dir, "code_cache")); }
    public File getExternalCacheDir() { return getCacheDir(); }
    public File getExternalFilesDir(String type) { return getFilesDir(); }
    public File getDir(String name, int mode) { return mk(new File(store.dir, "app_" + safe(name))); }
    public File getDataDir() { return store.dir; }
    public ClassLoader getClassLoader() { return Context.class.getClassLoader(); }
    public android.content.pm.ApplicationInfo getApplicationInfo() {
        var info = new android.content.pm.ApplicationInfo();
        info.dataDir = store.dir.getPath();
        info.packageName = getPackageName();
        return info;
    }
    public static final String ACTIVITY_SERVICE = "activity";
    @SuppressWarnings("unchecked")
    public <T> T getSystemService(Class<T> type) {
        if (type == android.app.ActivityManager.class) return (T) new android.app.ActivityManager();
        if (type == android.hardware.display.DisplayManager.class) return (T) new android.hardware.display.DisplayManager();
        return null;
    }
    private static File mk(File f) { f.mkdirs(); return f; }

    private static boolean isWindowsReserved(String s) {
        String base = s.contains(".") ? s.substring(0, s.indexOf('.')) : s;
        String upper = base.toUpperCase(Locale.ROOT);
        return upper.equals("CON") || upper.equals("PRN") || upper.equals("AUX") || upper.equals("NUL")
            || upper.matches("(COM|LPT)[1-9]");
    }

    static String safe(String n) {
        String raw = n == null ? "" : n;
        if (!raw.isEmpty() && raw.length() <= 100 && !raw.contains("..") && !raw.endsWith(".")
            && !isWindowsReserved(raw) && raw.matches("[a-z0-9._-]+")) {
            return raw;
        }
        String sanitized = raw.toLowerCase(Locale.ROOT).replaceAll("[^a-z0-9._-]", "_").replace("..", "_");
        while (sanitized.endsWith(".")) sanitized = sanitized.substring(0, sanitized.length() - 1);
        if (sanitized.isEmpty() || isWindowsReserved(sanitized)) sanitized = "pref";
        if (sanitized.length() > 80) sanitized = sanitized.substring(0, 80);
        try {
            byte[] digest = MessageDigest.getInstance("SHA-256").digest(raw.getBytes(StandardCharsets.UTF_8));
            return sanitized + "_" + HexFormat.of().formatHex(digest).substring(0, 12);
        } catch (Exception e) {
            return sanitized + "_" + Integer.toHexString(raw.hashCode());
        }
    }
}
