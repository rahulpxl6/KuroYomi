package me.zhanghai.android.libarchive;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;
import java.util.Enumeration;
import java.util.Locale;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/**
 * libarchive's handle API over java.util.zip, so ZIP and CBZ archives open. RAR, 7z and the rest fail on open.
 * Handles are numbers into a table here, standing in for native pointers.
 */
public final class Archive {
    private Archive() {}

    static final ConcurrentHashMap<Long, Object> HANDLES = new ConcurrentHashMap<>();
    private static final AtomicLong NEXT = new AtomicLong(1);

    private static final long MAX_ENTRY_BYTES = 64L * 1024L * 1024L;
    private static final long MAX_TOTAL_BYTES = 1024L * 1024L * 1024L;

    private static final class Reader {
        ZipFile zip;
        Enumeration<? extends ZipEntry> entries;
        ZipEntry current;
        long currentHandle;
        long totalBytes;
        Charset charset;

        void closeZip() {
            if (currentHandle != 0) {
                HANDLES.remove(currentHandle);
                currentHandle = 0;
            }
            current = null;
            entries = null;
            if (zip != null) {
                try { zip.close(); } catch (IOException ignored) {}
                zip = null;
            }
        }
    }

    static long put(Object o) { long h = NEXT.getAndIncrement(); HANDLES.put(h, o); return h; }

    private static Reader reader(long archive) {
        if (!(HANDLES.get(archive) instanceof Reader r)) throw new IllegalStateException("no archive " + archive);
        return r;
    }

    private static Charset resolveCharset(byte[] raw) {
        if (raw == null || raw.length == 0) return null;
        int n = raw.length;
        while (n > 0 && raw[n - 1] == 0) n--;
        if (n == 0) return null;
        String name = new String(raw, 0, n, StandardCharsets.UTF_8).trim();
        if (name.isEmpty()) return null;
        String lower = name.toLowerCase(Locale.ROOT);
        if (lower.equals("shift-jis") || lower.equals("shift_jis") || lower.equals("sjis")
            || lower.equals("cp932") || lower.equals("ms932") || lower.equals("windows-31j")) {
            if (Charset.isSupported("MS932")) return Charset.forName("MS932");
            if (Charset.isSupported("Shift_JIS")) return Charset.forName("Shift_JIS");
        }
        return Charset.isSupported(name) ? Charset.forName(name) : null;
    }

    private static ZipFile openZip(File file, Charset explicit) throws IOException {
        if (explicit != null) {
            return new ZipFile(file, explicit);
        }
        ZipFile z = null;
        try {
            z = new ZipFile(file, StandardCharsets.UTF_8);
            // Probe entry names eagerly so non-UTF-8 Japanese CBZs fall back cleanly to Shift-JIS/MS932.
            Enumeration<? extends ZipEntry> probe = z.entries();
            while (probe.hasMoreElements()) probe.nextElement();
            return z;
        } catch (IllegalArgumentException | java.util.zip.ZipException e) {
            if (z != null) {
                try { z.close(); } catch (IOException ignored) {}
            }
            if (e instanceof java.util.zip.ZipException ze) {
                String msg = ze.getMessage();
                if (msg == null || !msg.toLowerCase(Locale.ROOT).contains("cen header")) {
                    throw ze;
                }
            }
            Charset sjis = Charset.isSupported("MS932") ? Charset.forName("MS932")
                : Charset.isSupported("Shift_JIS") ? Charset.forName("Shift_JIS") : StandardCharsets.ISO_8859_1;
            return new ZipFile(file, sjis);
        } catch (Throwable t) {
            if (z != null) {
                try { z.close(); } catch (IOException ignored) {}
            }
            throw t;
        }
    }

    public static long readNew() { return put(new Reader()); }
    public static void readSupportFilterAll(long archive) {}
    public static void readSupportFormatAll(long archive) {}
    public static void setCharset(long archive, byte[] charset) {
        Reader r = reader(archive);
        r.charset = resolveCharset(charset);
    }

    public static void readOpenFileName(long archive, byte[] fileName, long blockSize) throws IOException {
        if (fileName == null) throw new IOException("archive file name is null");
        int n = fileName.length;
        while (n > 0 && fileName[n - 1] == 0) n--;
        Reader r = reader(archive);
        r.closeZip();
        r.totalBytes = 0L;
        File file = new File(new String(fileName, 0, n, StandardCharsets.UTF_8));
        try {
            r.zip = openZip(file, r.charset);
            r.entries = r.zip.entries();
        } catch (java.util.zip.ZipException e) {
            r.closeZip();
            throw new IOException("Only ZIP and CBZ archives open in KuroYomi", e);
        } catch (Throwable t) {
            r.closeZip();
            throw t;
        }
    }

    /** The next entry's handle, or 0 at the end, as libarchive's EOF. */
    public static long readNextHeader(long archive) {
        Reader r = reader(archive);
        if (r.currentHandle != 0) HANDLES.remove(r.currentHandle);
        if (r.entries == null || !r.entries.hasMoreElements()) { r.current = null; r.currentHandle = 0; return 0; }
        r.current = r.entries.nextElement();
        r.currentHandle = put(r.current);
        return r.currentHandle;
    }

    /** Writes the current entry into the file behind a ParcelFileDescriptor's number, bounded to guard against zip bombs. */
    public static void readDataIntoFd(long archive, int fd) throws IOException {
        Reader r = reader(archive);
        File out = android.os.ParcelFileDescriptor.fileOf(fd);
        if (out == null || r.zip == null || r.current == null) throw new IOException("nothing to write to descriptor " + fd);
        try (InputStream in = r.zip.getInputStream(r.current); FileOutputStream o = new FileOutputStream(out)) {
            byte[] buf = new byte[16384];
            long entryBytes = 0L;
            int n;
            while ((n = in.read(buf)) >= 0) {
                if (n > MAX_ENTRY_BYTES - entryBytes || n > MAX_TOTAL_BYTES - r.totalBytes) {
                    throw new IOException("Archive entry exceeds size limit");
                }
                entryBytes += n;
                r.totalBytes += n;
                o.write(buf, 0, n);
            }
        }
    }

    public static void readFree(long archive) {
        if (HANDLES.remove(archive) instanceof Reader r) {
            r.closeZip();
        }
    }
}
