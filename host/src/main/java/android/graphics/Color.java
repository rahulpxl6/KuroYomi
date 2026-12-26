package android.graphics;

import java.util.Locale;
import java.util.Map;

public class Color {
    public static final int BLACK = 0xFF000000;
    public static final int DKGRAY = 0xFF444444;
    public static final int GRAY = 0xFF888888;
    public static final int LTGRAY = 0xFFCCCCCC;
    public static final int WHITE = 0xFFFFFFFF;
    public static final int RED = 0xFFFF0000;
    public static final int GREEN = 0xFF00FF00;
    public static final int BLUE = 0xFF0000FF;
    public static final int YELLOW = 0xFFFFFF00;
    public static final int CYAN = 0xFF00FFFF;
    public static final int MAGENTA = 0xFFFF00FF;
    public static final int TRANSPARENT = 0;

    private static final Map<String, Integer> NAMED = Map.ofEntries(
        Map.entry("black", BLACK),
        Map.entry("darkgray", DKGRAY),
        Map.entry("darkgrey", DKGRAY),
        Map.entry("gray", GRAY),
        Map.entry("grey", GRAY),
        Map.entry("lightgray", LTGRAY),
        Map.entry("lightgrey", LTGRAY),
        Map.entry("white", WHITE),
        Map.entry("red", RED),
        Map.entry("green", GREEN),
        Map.entry("blue", BLUE),
        Map.entry("yellow", YELLOW),
        Map.entry("cyan", CYAN),
        Map.entry("magenta", MAGENTA),
        Map.entry("aqua", 0xFF00FFFF),
        Map.entry("fuchsia", 0xFFFF00FF),
        Map.entry("lime", 0xFF00FF00),
        Map.entry("maroon", 0xFF800000),
        Map.entry("navy", 0xFF000080),
        Map.entry("olive", 0xFF808000),
        Map.entry("purple", 0xFF800080),
        Map.entry("silver", 0xFFC0C0C0),
        Map.entry("teal", 0xFF008080)
    );

    public static int alpha(int color) { return color >>> 24; }
    public static int red(int color) { return (color >> 16) & 0xFF; }
    public static int green(int color) { return (color >> 8) & 0xFF; }
    public static int blue(int color) { return color & 0xFF; }
    public static int argb(int a, int r, int g, int b) { return ((a & 0xFF) << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF); }
    public static int rgb(int r, int g, int b) { return argb(255, r, g, b); }

    public static int parseColor(String s) {
        if (s == null || s.isEmpty()) throw new IllegalArgumentException("Unknown color");
        if (s.charAt(0) == '#') {
            String hex = s.substring(1);
            if (hex.length() != 6 && hex.length() != 8) {
                throw new IllegalArgumentException("Unknown color: " + s);
            }
            for (int i = 0; i < hex.length(); i++) {
                char c = hex.charAt(i);
                boolean isHex = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
                if (!isHex) throw new IllegalArgumentException("Unknown color: " + s);
            }
            long v = Long.parseLong(hex, 16);
            return (int) (hex.length() == 6 ? v | 0xFF000000L : v);
        }
        Integer named = NAMED.get(s.toLowerCase(Locale.ROOT));
        if (named != null) return named;
        throw new IllegalArgumentException("Unknown color: " + s);
    }
}
