package android.os;

/**
 * Reports a neutral desktop identity (aligned with the desktop WebView UA) instead of spoofing a
 * Pixel 9 / Android 16 phone, while keeping SDK_INT >= 34 for extension API checks.
 */
public class Build {
    public static final String MODEL = "Desktop", MANUFACTURER = "KuroYomi", BRAND = "kuroyomi", PRODUCT = "desktop", DEVICE = "desktop";
    public static final String ID = "KUROYOMI.DESKTOP", DISPLAY = ID, TYPE = "user", TAGS = "release-keys";
    public static final String HARDWARE = hostArch();
    public static final String FINGERPRINT = "kuroyomi/desktop/desktop:14/" + ID + "/1:user/release-keys";
    public static final String[] SUPPORTED_ABIS = { hostArch() };

    private static String hostArch() {
        String arch = System.getProperty("os.arch", "x86_64").toLowerCase(java.util.Locale.ROOT);
        return arch.contains("aarch64") || arch.contains("arm64") ? "arm64-v8a" : "x86_64";
    }

    public static class VERSION {
        public static final String RELEASE = "14";
        public static final int SDK_INT = 34;
    }
}
