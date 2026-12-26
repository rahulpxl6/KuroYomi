package android.os;

/** Posts runnables to a {@link Looper}'s thread. No extension needs the message-based APIs yet. */
public class Handler {
    private final Looper looper;

    public Handler() {
        Looper l = Looper.myLooper();
        if (l == null) throw new RuntimeException("Can't create handler inside thread that has not called Looper.prepare()");
        looper = l;
    }

    public Handler(Looper looper) {
        if (looper == null) throw new NullPointerException("looper is null");
        this.looper = looper;
    }

    public final Looper getLooper() { return looper; }

    public final boolean post(Runnable r) { return postAtTime(r, null, SystemClock.uptimeMillis()); }

    public final boolean postDelayed(Runnable r, long delayMillis) { return postDelayed(r, null, delayMillis); }

    public final boolean postDelayed(Runnable r, Object token, long delayMillis) {
        long now = SystemClock.uptimeMillis();
        long d = Math.max(0L, delayMillis);
        long when = d > Long.MAX_VALUE - now ? Long.MAX_VALUE : now + d;
        return postAtTime(r, token, when);
    }

    public final boolean postAtTime(Runnable r, long uptimeMillis) { return postAtTime(r, null, uptimeMillis); }

    public final boolean postAtTime(Runnable r, Object token, long uptimeMillis) {
        if (r == null) return false;
        return looper.enqueue(new Looper.Task(uptimeMillis, 0, r, this, token));
    }

    public final boolean postAtFrontOfQueue(Runnable r) { return postAtTime(r, null, 0L); }

    public final void removeCallbacks(Runnable r) { looper.remove(this, r, null); }

    public final void removeCallbacks(Runnable r, Object token) { looper.remove(this, r, token); }

    public final void removeCallbacksAndMessages(Object token) { looper.remove(this, null, token); }

    public final boolean hasCallbacks(Runnable r) { return looper.has(this, r); }

    public static Handler createAsync(Looper looper) { return new Handler(looper); }
}
