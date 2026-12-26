package android.content;

import java.io.File;
import java.io.IOException;
import java.io.Reader;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.Properties;
import java.util.Set;

/** SharedPreferences saved as a typed .properties file. Writes go through a temp file so a crash can't leave half a file. */
final class FilePreferences implements SharedPreferences {
    private static final char SEP = '\u001f';
    private final File file;
    private final Map<String, Object> values = new HashMap<>();

    FilePreferences(File file) {
        this.file = file;
        if (!file.exists()) return;
        Properties p = new Properties();
        try (Reader r = Files.newBufferedReader(file.toPath(), StandardCharsets.UTF_8)) {
            p.load(r);
        } catch (IOException e) {
            return;
        }
        for (String k : p.stringPropertyNames()) {
            String v = p.getProperty(k);
            if (v == null || v.length() < 2 || v.charAt(1) != ':') continue;
            String raw = v.substring(2);
            try {
                switch (v.charAt(0)) {
                    case 's': values.put(k, raw); break;
                    case 'i': values.put(k, Integer.parseInt(raw)); break;
                    case 'l': values.put(k, Long.parseLong(raw)); break;
                    case 'f': values.put(k, Float.parseFloat(raw)); break;
                    case 'b': values.put(k, Boolean.parseBoolean(raw)); break;
                    case 'L': {
                        Set<String> set = decodeStringSet(raw);
                        if (set != null) values.put(k, set);
                        break;
                    }
                    case 'S': {
                        // Legacy separator-delimited sets.
                        Set<String> set = new LinkedHashSet<>();
                        if (!raw.isEmpty()) for (String s : raw.split(String.valueOf(SEP), -1)) set.add(s);
                        values.put(k, set);
                        break;
                    }
                    default: break;
                }
            } catch (NumberFormatException ignored) {
                // skip a corrupt entry rather than losing the whole file
            }
        }
    }

    private static String encodeStringSet(Set<String> set) {
        StringBuilder sb = new StringBuilder();
        sb.append(set.size());
        for (String item : set) {
            String safeItem = item == null ? "" : item;
            sb.append(',').append(safeItem.length()).append(':').append(safeItem);
        }
        return sb.toString();
    }

    private static Set<String> decodeStringSet(String raw) {
        int pos = 0;
        int firstComma = raw.indexOf(',');
        int count;
        if (firstComma < 0) {
            count = Integer.parseInt(raw);
            return count == 0 ? new LinkedHashSet<>() : null;
        }
        count = Integer.parseInt(raw.substring(0, firstComma));
        if (count <= 0) return null;
        pos = firstComma + 1;
        Set<String> out = new LinkedHashSet<>();
        for (int i = 0; i < count; i++) {
            int colon = raw.indexOf(':', pos);
            if (colon < 0) return null;
            int len = Integer.parseInt(raw.substring(pos, colon));
            int start = colon + 1;
            if (len < 0 || len > raw.length() - start) return null;
            int end = start + len;
            out.add(raw.substring(start, end));
            pos = end;
            if (i + 1 < count) {
                if (pos >= raw.length() || raw.charAt(pos) != ',') return null;
                pos++;
            }
        }
        return pos == raw.length() ? out : null;
    }

    private synchronized Object get(String key) { return values.get(key); }

    @SuppressWarnings("unchecked")
    public synchronized Map<String, ?> getAll() {
        Map<String, Object> copy = new HashMap<>(values.size());
        values.forEach((k, v) -> copy.put(k, v instanceof Set<?> s ? new LinkedHashSet<>((Set<String>) s) : v));
        return copy;
    }
    public String getString(String k, String d) { return get(k) instanceof String s ? s : d; }
    @SuppressWarnings("unchecked")
    public Set<String> getStringSet(String k, Set<String> d) { return get(k) instanceof Set<?> s ? new LinkedHashSet<>((Set<String>) s) : d; }
    public int getInt(String k, int d) { return get(k) instanceof Integer i ? i : d; }
    public long getLong(String k, long d) { return get(k) instanceof Long l ? l : d; }
    public float getFloat(String k, float d) { return get(k) instanceof Float f ? f : d; }
    public boolean getBoolean(String k, boolean d) { return get(k) instanceof Boolean b ? b : d; }
    public synchronized boolean contains(String k) { return values.containsKey(k); }
    public Editor edit() { return new Ed(); }

    @SuppressWarnings("unchecked")
    private boolean save(Map<String, Object> snapshot) {
        Properties p = new Properties();
        snapshot.forEach((k, v) -> {
            String enc;
            if (v instanceof String s) enc = "s:" + s;
            else if (v instanceof Integer) enc = "i:" + v;
            else if (v instanceof Long) enc = "l:" + v;
            else if (v instanceof Float) enc = "f:" + v;
            else if (v instanceof Boolean) enc = "b:" + v;
            else enc = "L:" + encodeStringSet((Set<String>) v);
            p.setProperty(k, enc);
        });
        File tmp = null;
        try {
            File parent = file.getParentFile() != null ? file.getParentFile() : new File(".");
            if (!parent.exists() && !parent.mkdirs() && !parent.isDirectory()) {
                throw new IOException("failed to create prefs directory " + parent);
            }
            tmp = Files.createTempFile(parent.toPath(), file.getName(), ".tmp").toFile();
            try (Writer w = Files.newBufferedWriter(tmp.toPath(), StandardCharsets.UTF_8)) {
                p.store(w, null);
            }
            try {
                Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
            } catch (AtomicMoveNotSupportedException ignored) {
                Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            return true;
        } catch (IOException | RuntimeException e) {
            if (tmp != null) tmp.delete();
            System.err.println("prefs: failed to save " + file + ": " + e);
            return false;
        }
    }

    private final class Ed implements Editor {
        private final Map<String, Object> puts = new HashMap<>();
        private final Set<String> removes = new LinkedHashSet<>();
        private boolean clear;

        public synchronized Editor putString(String k, String v) { puts.put(k, v); return this; }
        public synchronized Editor putStringSet(String k, Set<String> v) { puts.put(k, v == null ? null : new LinkedHashSet<>(v)); return this; }
        public synchronized Editor putInt(String k, int v) { puts.put(k, v); return this; }
        public synchronized Editor putLong(String k, long v) { puts.put(k, v); return this; }
        public synchronized Editor putFloat(String k, float v) { puts.put(k, v); return this; }
        public synchronized Editor putBoolean(String k, boolean v) { puts.put(k, v); return this; }
        public synchronized Editor remove(String k) { removes.add(k); return this; }
        public synchronized Editor clear() { clear = true; return this; }

        public boolean commit() {
            final Map<String, Object> pendingPuts;
            final Set<String> pendingRemoves;
            final boolean pendingClear;
            synchronized (this) {
                pendingPuts = new HashMap<>(puts);
                pendingRemoves = new LinkedHashSet<>(removes);
                pendingClear = clear;
                puts.clear();
                removes.clear();
                clear = false;
            }
            synchronized (FilePreferences.this) {
                // Android SharedPreferences.Editor contract: clear -> removes -> puts.
                Map<String, Object> next = pendingClear ? new HashMap<>() : new HashMap<>(values);
                pendingRemoves.forEach(next::remove);
                pendingPuts.forEach((k, v) -> {
                    if (v == null) next.remove(k);
                    else next.put(k, v);
                });
                if (!save(next)) return false;
                values.clear();
                values.putAll(next);
                return true;
            }
        }

        public void apply() { commit(); }
    }
}
