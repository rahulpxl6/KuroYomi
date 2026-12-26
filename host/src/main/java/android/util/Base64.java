package android.util;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/** android.util.Base64 on top of java.util.Base64. Decoding takes either alphabet, padded or not. */
public final class Base64 {
    public static final int DEFAULT = 0, NO_PADDING = 1, NO_WRAP = 2, CRLF = 4, URL_SAFE = 8, NO_CLOSE = 16;

    private static byte[] slice(byte[] input, int offset, int len) {
        if (input == null) throw new NullPointerException("input is null");
        if (offset < 0 || len < 0 || offset > input.length - len) {
            throw new ArrayIndexOutOfBoundsException("offset=" + offset + " len=" + len + " length=" + input.length);
        }
        return (offset == 0 && len == input.length) ? input : Arrays.copyOfRange(input, offset, offset + len);
    }

    public static byte[] encode(byte[] input, int flags) {
        if (input == null) throw new NullPointerException("input is null");
        return encode(input, 0, input.length, flags);
    }

    public static byte[] encode(byte[] input, int offset, int len, int flags) {
        byte[] data = slice(input, offset, len);
        java.util.Base64.Encoder e = (flags & URL_SAFE) != 0 ? java.util.Base64.getUrlEncoder() : java.util.Base64.getEncoder();
        if ((flags & NO_PADDING) != 0) e = e.withoutPadding();
        byte[] out = e.encode(data);
        if ((flags & NO_WRAP) != 0 || out.length == 0) return out;
        // Android wraps at 76 chars and ends with a newline unless NO_WRAP.
        String s = new String(out, StandardCharsets.US_ASCII);
        String nl = (flags & CRLF) != 0 ? "\r\n" : "\n";
        StringBuilder sb = new StringBuilder(s.length() + (s.length() / 76 + 1) * nl.length());
        for (int i = 0; i < s.length(); i += 76) {
            sb.append(s, i, Math.min(s.length(), i + 76)).append(nl);
        }
        return sb.toString().getBytes(StandardCharsets.US_ASCII);
    }

    public static String encodeToString(byte[] input, int flags) {
        return new String(encode(input, flags), StandardCharsets.US_ASCII);
    }

    public static String encodeToString(byte[] input, int offset, int len, int flags) {
        return new String(encode(input, offset, len, flags), StandardCharsets.US_ASCII);
    }

    public static byte[] decode(String str, int flags) {
        if (str == null) throw new NullPointerException("str is null");
        String s = str.replaceAll("\\s", "").replace('-', '+').replace('_', '/');
        if (s.isEmpty()) return new byte[0];
        if (s.length() % 4 == 1) throw new IllegalArgumentException("bad base-64");
        while (s.length() % 4 != 0) s += "=";
        return java.util.Base64.getDecoder().decode(s);
    }

    public static byte[] decode(byte[] input, int flags) {
        if (input == null) throw new NullPointerException("input is null");
        return decode(input, 0, input.length, flags);
    }

    public static byte[] decode(byte[] input, int offset, int len, int flags) {
        byte[] data = slice(input, offset, len);
        return decode(new String(data, StandardCharsets.US_ASCII), flags);
    }
}
