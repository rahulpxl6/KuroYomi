package android.webkit;

import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public final class URLUtil {
    private static final Pattern CD_EXT_NAME = Pattern.compile("filename\\*\\s*=\\s*([^']*)'[^']*'([^;]+)", Pattern.CASE_INSENSITIVE);
    private static final Pattern CD_NAME = Pattern.compile("filename\\s*=\\s*(?:\"([^\"]+)\"|([^;]+))", Pattern.CASE_INSENSITIVE);

    public static boolean isHttpUrl(String url) { return url != null && url.regionMatches(true, 0, "http://", 0, 7); }
    public static boolean isHttpsUrl(String url) { return url != null && url.regionMatches(true, 0, "https://", 0, 8); }
    public static boolean isNetworkUrl(String url) { return isHttpUrl(url) || isHttpsUrl(url); }
    public static boolean isValidUrl(String url) {
        if (url == null || url.isEmpty()) return false;
        String u = url.toLowerCase(Locale.ROOT);
        return isNetworkUrl(url) || u.startsWith("file://") || u.startsWith("data:") || u.startsWith("about:") || u.startsWith("javascript:") || u.startsWith("content:");
    }

    public static String guessFileName(String url, String contentDisposition, String mimeType) {
        String candidate = parseContentDisposition(contentDisposition);
        if (candidate == null && url != null) {
            String path = url.replaceAll("[?#].*", "");
            try {
                path = URLDecoder.decode(path.replace("+", "%2B"), StandardCharsets.UTF_8);
            } catch (IllegalArgumentException ignored) {
                // Keep raw path when percent-encoding is malformed.
            }
            int schemeEnd = path.indexOf("://");
            if (schemeEnd >= 0) {
                int pathStart = path.indexOf('/', schemeEnd + 3);
                int backStart = path.indexOf('\\', schemeEnd + 3);
                int start = (pathStart < 0) ? backStart : (backStart < 0 ? pathStart : Math.min(pathStart, backStart));
                path = start < 0 ? "" : path.substring(start + 1);
            }
            int slash = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
            candidate = slash >= 0 ? path.substring(slash + 1) : path;
        }
        String safe = sanitizeFileName(candidate);
        if (safe.isEmpty()) safe = "downloadfile";
        if (!safe.contains(".") && mimeType != null) {
            String ext = extensionForMime(mimeType);
            if (!ext.isEmpty()) safe += "." + ext;
        }
        return safe;
    }

    private static String parseContentDisposition(String cd) {
        if (cd == null || cd.isBlank()) return null;
        Matcher ext = CD_EXT_NAME.matcher(cd);
        if (ext.find()) {
            String charsetName = ext.group(1) == null ? "" : ext.group(1).trim().replace("\"", "");
            java.nio.charset.Charset cs = StandardCharsets.UTF_8;
            if (!charsetName.isEmpty()) {
                try {
                    cs = java.nio.charset.Charset.forName(charsetName);
                } catch (Exception ignored) {
                    cs = StandardCharsets.UTF_8;
                }
            }
            String raw = ext.group(2).trim();
            if (raw.endsWith("\"")) raw = raw.substring(0, raw.length() - 1);
            try {
                return URLDecoder.decode(raw.replace("+", "%2B"), cs);
            } catch (IllegalArgumentException ignored) {
                return raw;
            }
        }
        Matcher m = CD_NAME.matcher(cd);
        if (m.find()) {
            String raw = m.group(1) != null ? m.group(1) : m.group(2);
            return raw == null ? null : raw.trim();
        }
        return null;
    }

    private static boolean isWindowsReservedName(String name) {
        int dot = name.indexOf('.');
        String base = (dot >= 0 ? name.substring(0, dot) : name).trim().toUpperCase(Locale.ROOT);
        return base.equals("CON") || base.equals("PRN") || base.equals("AUX") || base.equals("NUL")
            || base.matches("(COM|LPT)[1-9]");
    }

    private static String sanitizeFileName(String raw) {
        if (raw == null) return "";
        StringBuilder sb = new StringBuilder(raw.length());
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            if (c < 0x20 || c == 0x7f || c == '/' || c == '\\' || c == ':' || c == '*' || c == '?' || c == '"' || c == '<' || c == '>' || c == '|') {
                sb.append('_');
            } else {
                sb.append(c);
            }
        }
        String s = sb.toString().trim();
        while (s.endsWith(".") || s.endsWith(" ")) s = s.substring(0, s.length() - 1);
        if (s.isEmpty() || s.equals(".") || s.equals("..") || s.matches("^[._]+$") || isWindowsReservedName(s)) return "";
        return s;
    }

    private static String extensionForMime(String mimeType) {
        String base = mimeType.split(";", 2)[0].trim().toLowerCase(Locale.ROOT);
        return switch (base) {
            case "image/jpeg", "image/jpg" -> "jpg";
            case "image/png" -> "png";
            case "image/webp" -> "webp";
            case "image/gif" -> "gif";
            case "image/avif" -> "avif";
            case "image/jxl" -> "jxl";
            case "image/tiff" -> "tiff";
            case "image/bmp" -> "bmp";
            case "text/html" -> "html";
            case "text/plain" -> "txt";
            case "application/json" -> "json";
            case "application/pdf" -> "pdf";
            default -> "";
        };
    }
}
