package androidx.preference;

/** Holds what an extension declares for one setting. The Rust app draws it. */
public class Preference {
    public interface OnPreferenceChangeListener { boolean onPreferenceChange(Preference preference, Object newValue); }
    public interface OnPreferenceClickListener { boolean onPreferenceClick(Preference preference); }
    public interface SummaryProvider<T extends Preference> { CharSequence provideSummary(T preference); }

    private CharSequence title, summary;
    private String key;
    private Object defaultValue;
    private boolean enabled = true, visible = true;
    private OnPreferenceChangeListener changeListener;
    private OnPreferenceClickListener clickListener;
    private SummaryProvider<Preference> summaryProvider;

    public Preference() {}

    public void setOnPreferenceChangeListener(OnPreferenceChangeListener l) { changeListener = l; }
    public void setOnPreferenceClickListener(OnPreferenceClickListener l) { clickListener = l; }
    public OnPreferenceChangeListener hostChangeListener() { return changeListener; }
    public OnPreferenceClickListener hostClickListener() { return clickListener; }
    @SuppressWarnings("unchecked")
    public void setSummaryProvider(SummaryProvider<? extends Preference> provider) {
        this.summaryProvider = (SummaryProvider<Preference>) provider;
    }
    public SummaryProvider<? extends Preference> getSummaryProvider() { return summaryProvider; }
    public CharSequence hostSummary() {
        if (summaryProvider != null) {
            CharSequence provided = summaryProvider.provideSummary(this);
            if (provided != null) return provided;
        }
        return summary;
    }
    public CharSequence getTitle() { return title; }
    public void setTitle(CharSequence title) { this.title = title; }
    public CharSequence getSummary() { return summary; }
    public void setSummary(CharSequence summary) { this.summary = summary; }
    public boolean isEnabled() { return enabled; }
    public void setEnabled(boolean enabled) { this.enabled = enabled; }
    public boolean hostEnabled() { return enabled; }
    public boolean isVisible() { return visible; }
    public void setVisible(boolean visible) { this.visible = visible; }
    public boolean hostVisible() { return visible; }
    public String getKey() { return key; }
    public void setKey(String key) { this.key = key; }
    public void setDefaultValue(Object defaultValue) { this.defaultValue = defaultValue; }
    public Object hostDefaultValue() { return defaultValue; }
}
