package android.os;

public final class SystemClock {
    // Anchor monotonic clock to 0 so uptimeMillis()/elapsedRealtime() are never negative.
    private static final long START_NANOS = System.nanoTime();

    public static long uptimeMillis() {
        long delta = System.nanoTime() - START_NANOS;
        return delta <= 0L ? 0L : delta / 1_000_000L;
    }

    public static long elapsedRealtime() {
        return uptimeMillis();
    }
}
