package androidx.preference;

public class PreferenceScreen extends PreferenceGroup {
    private final android.content.Context context;

    public PreferenceScreen() { this(new android.content.Context()); }
    public PreferenceScreen(android.content.Context context) {
        super(context);
        this.context = context;
    }

    public android.content.Context getContext() { return context; }
}
