package android.graphics;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import javax.imageio.ImageIO;
import javax.imageio.ImageReader;
import javax.imageio.stream.ImageInputStream;

/** Decodes with ImageIO: JPEG, PNG, GIF and BMP, plus WebP through the TwelveMonkeys plugin. Null when it can't, as on Android. */
public class BitmapFactory {
    static { ImageIO.setUseCache(false); }
    public static class Options {
        public boolean inJustDecodeBounds;
        public boolean inMutable;
        public boolean inScaled = true;
        public int inSampleSize = 1;
        public Bitmap.Config inPreferredConfig = Bitmap.Config.ARGB_8888;
        public int outWidth = -1, outHeight = -1;
        public String outMimeType;
    }

    public static Bitmap decodeByteArray(byte[] data, int offset, int length) { return decodeByteArray(data, offset, length, null); }

    public static Bitmap decodeByteArray(byte[] data, int offset, int length, Options opts) {
        if (data == null || offset < 0 || length < 0 || offset > data.length - length) {
            resetOptions(opts);
            return null;
        }
        return decodeStream(new ByteArrayInputStream(data, offset, length), null, opts);
    }

    public static Bitmap decodeStream(InputStream is) { return decodeStream(is, null, null); }

    private static void resetOptions(Options opts) {
        if (opts != null) {
            opts.outWidth = -1;
            opts.outHeight = -1;
            opts.outMimeType = null;
        }
    }

    private static String normalizeMimeType(String formatName) {
        if (formatName == null) return null;
        String lower = formatName.trim().toLowerCase(java.util.Locale.ROOT);
        return switch (lower) {
            case "jpg", "jpeg" -> "image/jpeg";
            case "tif", "tiff" -> "image/tiff";
            case "jpeg 2000", "jpeg2000", "jp2" -> "image/jp2";
            default -> "image/" + lower;
        };
    }

    private static int powerOfTwoSampleSize(int raw) {
        return raw <= 1 ? 1 : Integer.highestOneBit(raw);
    }

    public static Bitmap decodeStream(InputStream is, Rect outPadding, Options opts) {
        resetOptions(opts);
        if (is == null) return null;
        try (ImageInputStream in = ImageIO.createImageInputStream(is)) {
            if (in == null) return null;
            var readers = ImageIO.getImageReaders(in);
            if (!readers.hasNext()) return null;
            ImageReader reader = readers.next();
            try {
                reader.setInput(in, true, true);
                if (opts != null) {
                    opts.outWidth = reader.getWidth(0);
                    opts.outHeight = reader.getHeight(0);
                    opts.outMimeType = normalizeMimeType(reader.getFormatName());
                    if (opts.inJustDecodeBounds) return null;
                }
                var param = reader.getDefaultReadParam();
                int sample = opts == null ? 1 : powerOfTwoSampleSize(opts.inSampleSize);
                if (sample > 1) param.setSourceSubsampling(sample, sample, 0, 0);
                var decoded = reader.read(0, param);
                if (decoded == null) {
                    resetOptions(opts);
                    return null;
                }
                Bitmap.Config preferred = opts == null ? Bitmap.Config.ARGB_8888 : opts.inPreferredConfig;
                Bitmap out = Bitmap.of(decoded, preferred);
                if (opts != null && out != null) {
                    opts.outWidth = out.getWidth();
                    opts.outHeight = out.getHeight();
                }
                return out;
            } finally {
                reader.dispose();
            }
        } catch (IOException | RuntimeException e) {
            resetOptions(opts);
            return null;
        }
    }

    public static Bitmap decodeFile(String pathName) { return decodeFile(pathName, null); }

    public static Bitmap decodeFile(String pathName, Options opts) {
        if (pathName == null) {
            resetOptions(opts);
            return null;
        }
        try (InputStream in = new java.io.FileInputStream(pathName)) {
            return decodeStream(in, null, opts);
        } catch (IOException e) {
            resetOptions(opts);
            return null;
        }
    }
}
