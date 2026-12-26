package tachiyomi.decoder;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Rect;
import java.io.InputStream;

/**
 * Mihon's native decoder, done with BitmapFactory: the formats ImageIO reads, not JPEG XL or AVIF.
 * The static $default methods are what Kotlin callers compile to when they skip default arguments.
 */
public final class ImageDecoder {
    public static final Companion Companion = new Companion();
    private volatile Bitmap image;
    private final int width;
    private final int height;

    private ImageDecoder(Bitmap image) {
        this.image = image;
        this.width = image.getWidth();
        this.height = image.getHeight();
    }

    public int getWidth() { return width; }
    public int getHeight() { return height; }
    public synchronized void recycle() {
        Bitmap img = image;
        if (img != null) {
            image = null;
            img.recycle();
        }
    }

    public Bitmap decode(Rect region, int sampleSize) {
        Bitmap img = image;
        if (img == null || img.isRecycled()) return null;
        int iw = img.getWidth(), ih = img.getHeight();
        Rect clamped;
        if (region == null) {
            clamped = new Rect(0, 0, iw, ih);
        } else {
            int l = Math.max(0, Math.min(iw, region.left));
            int t = Math.max(0, Math.min(ih, region.top));
            int r = Math.max(0, Math.min(iw, region.right));
            int b = Math.max(0, Math.min(ih, region.bottom));
            if (l >= r || t >= b) return null;
            clamped = new Rect(l, t, r, b);
        }
        Bitmap part = clamped.left == 0 && clamped.top == 0 && clamped.width() == iw && clamped.height() == ih
            ? img.copy(img.getConfig(), true)
            : Bitmap.createBitmap(img, clamped.left, clamped.top, clamped.width(), clamped.height());
        int s = Math.max(1, sampleSize);
        if (s == 1) return part;
        try {
            return Bitmap.createScaledBitmap(part, Math.max(1, part.getWidth() / s), Math.max(1, part.getHeight() / s), true);
        } finally {
            part.recycle();
        }
    }

    public static Bitmap decode$default(ImageDecoder d, Rect region, int sampleSize, int mask, Object unused) {
        if (d == null) return null;
        if ((mask & 1) != 0) region = new Rect(0, 0, d.getWidth(), d.getHeight());
        if ((mask & 2) != 0) sampleSize = 1;
        return d.decode(region, sampleSize);
    }

    public static final class Companion {
        private Companion() {}

        public ImageDecoder newInstance(InputStream stream, boolean cropBorders, byte[] displayProfile) {
            if (stream == null) return null;
            Bitmap b = BitmapFactory.decodeStream(stream);
            return b == null ? null : new ImageDecoder(b);
        }

        public static ImageDecoder newInstance$default(Companion c, InputStream stream, boolean cropBorders, byte[] displayProfile, int mask, Object unused) {
            if (c == null) return null;
            if ((mask & 2) != 0) cropBorders = false;
            if ((mask & 4) != 0) displayProfile = null;
            return c.newInstance(stream, cropBorders, displayProfile);
        }
    }
}
