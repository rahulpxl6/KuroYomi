package androidx.preference;

import java.util.HashSet;
import java.util.Set;

public class MultiSelectListPreference extends DialogPreference {
    private CharSequence[] entries = new CharSequence[0], entryValues = new CharSequence[0];
    private Set<String> values = new HashSet<>();

    public MultiSelectListPreference(android.content.Context context) {}
    public void setEntries(CharSequence[] entries) { this.entries = entries != null ? entries : new CharSequence[0]; }
    public CharSequence[] getEntries() { return entries != null ? entries : new CharSequence[0]; }
    public void setEntryValues(CharSequence[] values) { this.entryValues = values != null ? values : new CharSequence[0]; }
    public CharSequence[] getEntryValues() { return entryValues != null ? entryValues : new CharSequence[0]; }
    public void setValues(Set<String> values) { this.values = values != null ? new HashSet<>(values) : new HashSet<>(); }
    public Set<String> getValues() { return values != null ? values : new HashSet<>(); }
    public int findIndexOfValue(String v) {
        if (v == null || entryValues == null) return -1;
        for (int i = 0; i < entryValues.length; i++) {
            CharSequence ev = entryValues[i];
            if (ev != null && ev.toString().equals(v)) return i;
        }
        return -1;
    }
}
