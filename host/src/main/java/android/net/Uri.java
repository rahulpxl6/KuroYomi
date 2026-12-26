package android.net;

import java.net.URI;
import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** The parts of Android's Uri that extensions read. Strings that don't parse still work as plain text. */
public class Uri {
    private final String s;
    private final URI u;

    private Uri(String s) {
        this.s = s == null ? "" : s;
        URI parsed;
        try {
            parsed = new URI(this.s);
        } catch (Exception e) {
            try {
                parsed = new URI(escapeUnsafe(this.s));
            } catch (Exception e2) {
                parsed = null;
            }
        }
        u = parsed;
    }

    private static String escapeUnsafe(String raw) {
        StringBuilder sb = new StringBuilder(raw.length() + 16);
        int schemeSep = raw.indexOf("://");
        int authEnd = schemeSep >= 0 ? raw.length() : 0;
        if (schemeSep >= 0) {
            for (int k = schemeSep + 3; k < raw.length(); k++) {
                char ch = raw.charAt(k);
                if (ch == '/' || ch == '?' || ch == '#') {
                    authEnd = k;
                    break;
                }
            }
        }
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            switch (c) {
                case '%' -> {
                    boolean validHex = i + 2 < raw.length() && isHex(raw.charAt(i + 1)) && isHex(raw.charAt(i + 2));
                    sb.append(validHex ? "%" : "%25");
                }
                case '[' -> sb.append(i >= authEnd ? "%5B" : "[");
                case ']' -> sb.append(i >= authEnd ? "%5D" : "]");
                case ' ' -> sb.append("%20");
                case '|' -> sb.append("%7C");
                case '^' -> sb.append("%5E");
                case '`' -> sb.append("%60");
                case '{' -> sb.append("%7B");
                case '}' -> sb.append("%7D");
                case '<' -> sb.append("%3C");
                case '>' -> sb.append("%3E");
                case '"' -> sb.append("%22");
                case '\\' -> sb.append("%5C");
                default -> sb.append(c);
            }
        }
        return sb.toString();
    }

    private static boolean isHex(char c) {
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
    }

    private static String percentDecode(String raw, boolean plusAsSpace) {
        String prepared = plusAsSpace ? raw : raw.replace("+", "%2B");
        try {
            return URLDecoder.decode(prepared, StandardCharsets.UTF_8);
        } catch (IllegalArgumentException e) {
            return raw;
        }
    }

    public static Uri parse(String s) { return new Uri(s); }
    public static String encode(String s) {
        return s == null ? null : java.net.URLEncoder.encode(s, StandardCharsets.UTF_8).replace("+", "%20");
    }

    public String getScheme() { return u == null ? null : u.getScheme(); }
    public String getHost() { return u == null ? null : u.getHost(); }
    public int getPort() { return u == null ? -1 : u.getPort(); }
    public String getAuthority() { return u == null ? null : u.getAuthority(); }
    public String getPath() { return u == null ? null : u.getPath(); }
    public String getEncodedPath() { return u == null ? null : u.getRawPath(); }
    public String getQuery() { return u == null ? null : u.getQuery(); }
    public String getEncodedQuery() { return u == null ? null : u.getRawQuery(); }
    public String getFragment() { return u == null ? null : u.getFragment(); }

    public List<String> getPathSegments() {
        List<String> out = new ArrayList<>();
        // Split raw path BEFORE decoding so %2F stays inside its segment.
        String p = getEncodedPath();
        if (p != null) {
            for (String seg : p.split("/")) {
                if (!seg.isEmpty()) out.add(percentDecode(seg, false));
            }
        }
        return out;
    }

    public String getLastPathSegment() {
        List<String> segs = getPathSegments();
        return segs.isEmpty() ? null : segs.get(segs.size() - 1);
    }

    public String getQueryParameter(String key) {
        if (key == null) return null;
        String q = getEncodedQuery();
        if (q == null || q.isEmpty()) return null;
        for (String pair : q.split("&")) {
            if (pair.isEmpty()) continue;
            int eq = pair.indexOf('=');
            String k = percentDecode(eq < 0 ? pair : pair.substring(0, eq), true);
            if (k.equals(key)) {
                if (eq < 0 || eq + 1 >= pair.length()) return "";
                return percentDecode(pair.substring(eq + 1), true);
            }
        }
        return null;
    }

    @Override public String toString() { return s; }
    @Override public boolean equals(Object o) { return o instanceof Uri other && other.s.equals(s); }
    @Override public int hashCode() { return s.hashCode(); }
    public Builder buildUpon() { return new Builder(s); }

    /** Builds on the string form, appending encoded path segments and query parameters. */
    public static final class Builder {
        private String scheme, authority, path = "", query, fragment;
        public Builder() {}
        Builder(String uri) {
            Uri u = Uri.parse(uri);
            if (u.u == null) { path = uri; return; }
            scheme = u.u.getScheme();
            authority = u.u.getRawAuthority();
            path = u.u.getRawPath() == null ? "" : u.u.getRawPath();
            query = u.u.getRawQuery();
            fragment = u.u.getRawFragment();
        }
        public Builder scheme(String s) { scheme = s; return this; }
        public Builder authority(String a) { authority = a; return this; }
        public Builder encodedAuthority(String a) { authority = a; return this; }
        public Builder path(String p) { path = p == null ? "" : p.replace(" ", "%20"); return this; }
        public Builder encodedPath(String p) { path = p == null ? "" : p; return this; }
        public Builder appendPath(String segment) { return appendEncodedPath(encode(segment == null ? "" : segment)); }
        public Builder appendEncodedPath(String segment) {
            if (segment == null) return this;
            path = (path.endsWith("/") ? path : path + "/") + (segment.startsWith("/") ? segment.substring(1) : segment);
            return this;
        }
        public Builder appendQueryParameter(String key, String value) {
            if (key == null) return this;
            String pair = encode(key) + "=" + encode(value == null ? "" : value);
            query = query == null || query.isEmpty() ? pair : query + "&" + pair;
            return this;
        }
        public Builder encodedQuery(String q) { query = q; return this; }
        public Builder query(String q) { query = q; return this; }
        public Builder clearQuery() { query = null; return this; }
        public Builder fragment(String f) { fragment = f; return this; }
        public Uri build() {
            StringBuilder b = new StringBuilder();
            if (scheme != null) b.append(scheme).append(':');
            if (authority != null) b.append("//").append(authority);
            if (authority != null && !path.isEmpty() && !path.startsWith("/")) b.append('/');
            b.append(path);
            if (query != null) b.append('?').append(query);
            if (fragment != null) b.append('#').append(fragment);
            return Uri.parse(b.toString());
        }
        @Override public String toString() { return build().toString(); }
    }
}
